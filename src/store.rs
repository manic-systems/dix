//! Provides an interface for querying data from the nix store.
//!
//! - [`DbConnection`] is a direct connection to the underlying sqlite database.
//! - [`CommandBackend`] uses nix commands to interact with the store.
mod db;
pub mod nix_command;
mod queries;
// Make the test db available for the rest of the crate.
#[cfg(test)] pub mod test_utils;

use std::{
  fmt::Display,
  path::Path,
};

pub use db::DbConnection;
use misstep::{
  Result,
  ResultExt as _,
  bail,
  report,
};
pub use nix_command::CommandBackend;
use tracing::warn;

use crate::{
  SnapshotDocument,
  StorePath,
  StorePathInfo,
  StoreSnapshot,
};

/// The normal database connection
pub const DATABASE_PATH: &str = "file:/nix/var/nix/db/db.sqlite";

/// Queries Nix store data for one path using a caller-provided backend.
///
/// # Returns
///
/// The closure of `path` with NAR sizes, and its direct packages.
///
/// # Errors
///
/// Returns an error if the backend cannot query the path, or the path is not
/// a valid store path.
pub fn query_store_snapshot_with_backend(
  backend: &dyn StoreBackend,
  path: &StorePath,
) -> Result<StoreSnapshot> {
  tracing::debug!(path = %path.display(), "querying closure path info");
  let closure = backend.query_closure_path_info(path).with_context(|| {
    format!("failed to query closure path info of '{}'", path.display())
  })?;
  // The closure of a valid path contains at least the path itself.
  if closure.is_empty() {
    bail!("'{}' is not a valid store path", path.display());
  }

  tracing::debug!(path = %path.display(), "querying direct packages");
  let direct = query_direct_packages(backend, path).with_context(|| {
    format!("failed to query direct packages of '{}'", path.display())
  })?;

  Ok(StoreSnapshot { closure, direct })
}

/// Name suffixes of the environments that hold the packages a NixOS system or
/// home-manager generation installs.
const PACKAGE_ENV_SUFFIXES: [&str; 2] = ["-system-path", "-home-manager-path"];

/// Queries the direct packages of `path`.
///
/// If `path` references a package environment, such as a NixOS system's
/// `system-path`, these are the environment's references. Otherwise they are
/// the references of `path` itself.
///
/// # Returns
///
/// The direct packages, without `path` or the environment itself.
///
/// # Errors
///
/// Returns an error if the backend cannot query the references.
fn query_direct_packages(
  backend: &dyn StoreBackend,
  path: &StorePath,
) -> Result<Vec<StorePath>> {
  let references = backend.query_references(path)?;
  let env = references
    .iter()
    .find(|reference| {
      PACKAGE_ENV_SUFFIXES
        .iter()
        .any(|suffix| reference.as_str().ends_with(suffix))
    })
    .cloned();

  let (root, mut direct) = match env {
    Some(env) => {
      tracing::debug!(env = %env.display(), "using package environment");
      let direct = backend.query_references(&env)?;
      (env, direct)
    },
    None => (path.clone(), references),
  };
  direct.retain(|reference| *reference != root);
  Ok(direct)
}

/// A handle to the local Nix store.
///
/// It queries the Nix database, and falls back to Nix commands if the database
/// cannot be opened or queried. Reuse one handle for several queries, so the
/// database is opened only once.
pub struct Store(CombinedStoreBackend);

impl Store {
  /// Opens the local Nix store.
  ///
  /// The database is never opened with `?immutable=1`, since that can silently
  /// produce wrong results while Nix writes to it. If it cannot be opened, a
  /// warning is logged and queries use Nix commands.
  #[must_use]
  pub fn open() -> Self {
    Self(CombinedStoreBackend::open())
  }

  /// Canonicalizes `path` and queries a
  /// [`SnapshotDocument`](crate::SnapshotDocument) for it.
  ///
  /// # Returns
  ///
  /// A snapshot of the store path that `path` resolves to.
  ///
  /// # Errors
  ///
  /// Returns an error if the path cannot be canonicalized, does not resolve to
  /// a store path, or the store queries fail.
  pub fn query_snapshot_document(
    &self,
    path: &Path,
  ) -> Result<SnapshotDocument> {
    let canonical = path.canonicalize().with_context(|| {
      format!("failed to canonicalize path '{}'", path.display())
    })?;
    let store_path = canonical
      .into_os_string()
      .into_string()
      .map_err(|path| report!("path '{}' is not valid unicode", path.display()))
      .and_then(StorePath::try_from)?;
    let snapshot = query_store_snapshot_with_backend(&self.0, &store_path)?;
    Ok(SnapshotDocument {
      path: store_path,
      snapshot,
    })
  }
}

/// Defines an interface for interacting with a Nix database.
///
/// This allows us to construct a backend that can fall back
/// to e.g. shell commands should something go wrong.
pub trait StoreBackend: Display {
  /// Queries the direct references of a store path.
  ///
  /// # Errors
  ///
  /// Returns an error if the backend query fails.
  fn query_references(&self, path: &StorePath) -> Result<Vec<StorePath>>;
  /// Queries all dependencies of a store path with their NAR sizes.
  ///
  /// # Errors
  ///
  /// Returns an error if the backend query fails or path information cannot be
  /// read.
  fn query_closure_path_info(
    &self,
    path: &StorePath,
  ) -> Result<Vec<StorePathInfo>>;
}

/// combines multiple store backends by falling back to the next one if the
/// current one fails.
///
/// Queries try backends in order.
pub struct CombinedStoreBackend {
  /// The underlying store backend implementations.
  backends: Vec<Box<dyn StoreBackend>>,
}

impl CombinedStoreBackend {
  #[must_use]
  pub fn new(backends: Vec<Box<dyn StoreBackend>>) -> Self {
    Self { backends }
  }

  /// Tries the sqlite database first, then falls back to Nix commands.
  fn open() -> Self {
    let mut backends: Vec<Box<dyn StoreBackend>> = Vec::new();
    match DbConnection::open(DATABASE_PATH) {
      Ok(db) => backends.push(Box::new(db)),
      Err(err) => warn!("Unable to open the Nix database, falling back: {err}"),
    }
    backends.push(Box::new(CommandBackend));
    Self::new(backends)
  }

  // tries to execute a query until it succeeds or all backends have been tried
  fn fallback_query<F, Ret>(&self, query: F, path: &StorePath) -> Result<Ret>
  where
    F: Fn(&dyn StoreBackend, &StorePath) -> Result<Ret>,
  {
    let mut combined_err: Option<misstep::Report> = None;
    // attempt to cycle through backends until a successful query is made
    for (i, backend) in self.backends.iter().enumerate() {
      let res = query(backend.as_ref(), path);
      match res {
        Ok(_) => return res,
        Err(err) => {
          warn!(
            "Failed to query path {path:?} on current backend {backend} \
             ({i}): {}",
            &err
          );
          combined_err = match combined_err {
            Some(combined) => Some(combined.context(err)),
            None => Some(err),
          };
        },
      }
    }
    warn!("All store backends for path {path:?} failed");
    Err(combined_err.unwrap_or_else(|| report!("No internal stores to query.")))
  }
}

impl Display for CombinedStoreBackend {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(f, "CombinedStoreBackend({} backends)", self.backends.len())
  }
}

impl StoreBackend for CombinedStoreBackend {
  fn query_references(&self, path: &StorePath) -> Result<Vec<StorePath>> {
    self.fallback_query(|backend, path| backend.query_references(path), path)
  }

  fn query_closure_path_info(
    &self,
    path: &StorePath,
  ) -> Result<Vec<StorePathInfo>> {
    self.fallback_query(
      |backend, path| backend.query_closure_path_info(path),
      path,
    )
  }
}

#[cfg(test)]
mod test {
  use std::fmt;

  use size::Size;

  use super::*;

  fn dummy_path() -> StorePath {
    StorePath::try_from(String::from(
      "/nix/store/0123456789abcdefghijklmnopqrstuv-dummy",
    ))
    .unwrap()
  }

  struct MockStoreBackend {
    name:       String,
    fail_query: bool,
  }

  impl MockStoreBackend {
    fn new(name: &str, fail_query: bool) -> Self {
      Self {
        name: name.to_string(),
        fail_query,
      }
    }
  }

  impl Display for MockStoreBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      write!(f, "MockStoreBackend({})", self.name)
    }
  }

  impl StoreBackend for MockStoreBackend {
    fn query_references(&self, _path: &StorePath) -> Result<Vec<StorePath>> {
      if self.fail_query {
        Err(report!("Query failed"))
      } else {
        Ok(Vec::new())
      }
    }

    fn query_closure_path_info(
      &self,
      _path: &StorePath,
    ) -> Result<Vec<StorePathInfo>> {
      if self.fail_query {
        Err(report!("Query failed"))
      } else {
        Ok(vec![StorePathInfo {
          path:     dummy_path(),
          nar_size: Size::from_bytes(100),
        }])
      }
    }
  }

  #[test]
  fn test_query_fallback() {
    let f1 = Box::new(MockStoreBackend::new("f1", true));
    let f2 = Box::new(MockStoreBackend::new("f2", false));
    let combined = CombinedStoreBackend::new(vec![f1, f2]);

    let res = test_utils::closure_size(&combined, &dummy_path());
    assert!(res.is_ok());
    assert_eq!(res.unwrap(), Size::from_bytes(100));
  }

  #[test]
  fn test_path_query_fallback() {
    let f1 = Box::new(MockStoreBackend::new("f1", true));
    let f2 = Box::new(MockStoreBackend::new("f2", false));
    let combined = CombinedStoreBackend::new(vec![f1, f2]);

    let res = combined.query_references(&dummy_path());
    assert!(res.is_ok());
    assert_eq!(res.unwrap(), Vec::new());
  }

  #[test]
  fn test_query_all_fail() {
    let f1 = Box::new(MockStoreBackend::new("f1", true));
    let f2 = Box::new(MockStoreBackend::new("f2", true));
    let combined = CombinedStoreBackend::new(vec![f1, f2]);

    let res = test_utils::closure_size(&combined, &dummy_path());
    assert!(res.is_err());
  }
}
