use std::{
  collections::BTreeMap,
  fs,
  io,
  path::{
    Path,
    PathBuf,
  },
};

use ini::{
  Ini,
  ParseOption,
};
use misstep::{
  Result,
  ResultExt as _,
  bail,
};

/// Predicted NixOS switch action for a changed, active system service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceAction {
  /// Stop before activation and start afterwards (this is the NixOS default).
  StopThenStart,
  /// Restart after activation without a separate stop phase.
  Restart,
  /// Ask the running service to reload its configuration.
  Reload,
  /// Stop and leave the next start to an associated socket.
  SocketActivate,
  /// Leave the running service alone because of its switch policy.
  Skip,
}

const UNIT_DIR: &str = "etc/systemd/system";

/// Predict service changes between two local NixOS system toplevels.
///
/// We should note that this assumes every concrete service in the old unit
/// directory is *active* and includes instances named by drop-ins or dependency
/// links but NOT bare templates or instances known only to the running Systemd
/// manager. For a known set of active units we'll use [`diff_active_services`]
/// instead.
///
/// # Errors
///
/// Returns an error if a unit directory or relevant unit cannot be read or
/// parsed.
pub fn diff_services(
  old: &Path,
  new: &Path,
) -> Result<BTreeMap<String, ServiceAction>> {
  let dir = old.join(UNIT_DIR);
  let mut names = std::collections::BTreeSet::new();
  for entry in entries(&dir)? {
    let entry = entry?;
    let file = entry.file_name();
    let Some(name) = file.to_str() else { continue };
    if matches!(
      Path::new(name).extension().and_then(|s| s.to_str()),
      Some("wants" | "requires")
    ) {
      for link in entries(&entry.path())? {
        if let Some(instance) = link?.file_name().to_str()
          && instance.contains('@')
          && instance.ends_with(".service")
          && !instance.ends_with("@.service")
        {
          names.insert(instance.to_owned());
        }
      }
    } else if let Some(instance) = name.strip_suffix(".service.d") {
      if instance.contains('@') && !instance.ends_with('@') {
        names.insert(format!("{instance}.service"));
      }
    } else if name.ends_with(".service") && !name.ends_with("@.service") {
      // NixOS places aliases beside the real unit as relative symlinks.
      if entry.file_type()?.is_symlink() {
        let target = fs::read_link(entry.path())?;
        if target.is_relative()
          && target.components().count() == 1
          && target.extension().is_some_and(|ext| ext == "service")
        {
          continue;
        }
      }

      names.insert(name.to_owned());
    }
  }

  diff_active_services(old, new, names)
}

/// Predict actions for the supplied active or activating NixOS system services.
///
/// Pass canonical names such as `sshd.service` (or, e.g., `worker@one.service`)
/// and local system toplevels but not closure snapshots. Results are ordered by
/// name. Only changes to existing services are reported. Additions, removals,
/// masked units, activation script requests or indirect dependency effects are
/// not.
///
/// # Errors
///
/// Returns an error for invalid service names, missing unit directories or
/// unreadable or malformed unit definitions.
pub fn diff_active_services(
  old: &Path,
  new: &Path,
  active: impl IntoIterator<Item = impl AsRef<str>>,
) -> Result<BTreeMap<String, ServiceAction>> {
  let old = old.join(UNIT_DIR);
  let new = new.join(UNIT_DIR);
  entries(&old)?;
  entries(&new)?;

  let mut actions = BTreeMap::new();
  for name in active {
    let name = name.as_ref();
    let Some(stem) = name.strip_suffix(".service") else {
      bail!("invalid service name: {name}")
    };
    if stem.is_empty()
      || stem.ends_with('@')
      || stem.starts_with('@')
      || name.contains('/')
    {
      bail!("invalid service name: {name}");
    }
    if let Some(action) = compare(&old, &new, name, stem)
      .with_context(|| format!("failed to compare {name}"))?
    {
      actions.insert(name.to_owned(), action);
    }
  }

  Ok(actions)
}

fn entries(dir: &Path) -> Result<fs::ReadDir> {
  Ok(
    fs::read_dir(dir)
      .with_context(|| format!("failed to read {}", dir.display()))?,
  )
}

fn present(path: &Path) -> io::Result<bool> {
  match path.canonicalize() {
    Ok(target) => Ok(target != Path::new("/dev/null")),
    Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
    Err(e) => Err(e),
  }
}

fn dropins(dir: &Path, name: &str) -> Result<Vec<PathBuf>> {
  let path = dir.join(format!("{name}.d"));
  let mut files = Vec::new();
  if path.try_exists()? {
    for entry in entries(&path)? {
      let file = entry?.path();
      if file.extension().is_some_and(|ext| ext == "conf") && present(&file)? {
        files.push(file);
      }
    }
    files.sort_unstable();
  }

  Ok(files)
}

fn compare(
  old: &Path,
  new: &Path,
  name: &str,
  stem: &str,
) -> Result<Option<ServiceAction>> {
  let mut base = name.to_owned();
  let mut socket = stem;
  let mut old_instance = Vec::new();
  let mut new_instance = Vec::new();
  if let Some((prefix, _)) = stem.split_once('@')
    && !old.join(name).try_exists()?
    && !new.join(name).try_exists()?
  {
    base = format!("{prefix}@.service");
    socket = prefix;
    old_instance = dropins(old, name)?;
    new_instance = dropins(new, name)?;

    // Losing the last managed instance override is a removal, not a restart.
    if !old_instance.is_empty() && new_instance.is_empty() {
      return Ok(None);
    }
  }
  if !present(&old.join(&base))? || !present(&new.join(&base))? {
    return Ok(None);
  }

  let before = Unit::load(old, &base, old_instance)?;
  let after = Unit::load(new, &base, new_instance)?;

  after.action(&before, new, socket)
}

#[derive(Default)]
struct Unit(BTreeMap<String, BTreeMap<String, Vec<String>>>);

impl Unit {
  fn load(dir: &Path, base: &str, instance: Vec<PathBuf>) -> Result<Self> {
    let mut unit = Self::default();
    for path in std::iter::once(dir.join(base))
      .chain(dropins(dir, base)?)
      .chain(instance)
    {
      let data = fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
      unit
        .merge(&data)
        .with_context(|| format!("failed to parse {}", path.display()))?;
    }

    Ok(unit)
  }

  fn merge(&mut self, data: &str) -> Result<()> {
    // XXX: we're doing this to match switch-to-configuration-ng. If it chanages
    // then so must we. The gist is that Systemd escapes must remain literal.
    // All the more reason to rewrite s-t-c-ng hint hint wink wink.
    let ini = Ini::load_from_str_opt(data, ParseOption {
      enabled_escape: false,
      ..Default::default()
    })?;

    for (section, properties) in &ini {
      let Some(section) = section else { continue };
      if section == "Install" {
        continue;
      }
      let keys = self.0.entry(section.to_owned()).or_default();
      for (key, value) in properties {
        let values = keys.entry(key.to_owned()).or_default();
        if value.is_empty() {
          values.clear();
        } else {
          values.push(value.to_owned());
        }
      }
    }

    Ok(())
  }

  fn get(&self, section: &str, key: &str) -> Option<&Vec<String>> {
    self.0.get(section)?.get(key)
  }

  fn flag(&self, section: &str, key: &str, default: bool) -> bool {
    self
      .get(section, key)
      .and_then(|v| v.last())
      .map_or(default, |v| {
        matches!(v.as_str(), "yes" | "true" | "on" | "1")
      })
  }

  fn action(
    &self,
    old: &Self,
    dir: &Path,
    socket: &str,
  ) -> Result<Option<ServiceAction>> {
    let mut action = None;
    for (section, keys) in old.0.iter().chain(&self.0) {
      for key in keys.keys() {
        let new = self.get(section, key);
        if old.get(section, key) == new {
          continue;
        }
        match (section.as_str(), key.as_str()) {
          (
            "Unit",
            "Description" | "Documentation" | "OnFailure" | "OnSuccess"
            | "OnFailureJobMode" | "IgnoreOnIsolate" | "StopWhenUnneeded"
            | "RefuseManualStart" | "RefuseManualStop" | "AllowIsolate"
            | "CollectMode" | "SourcePath",
          ) => (),
          ("Unit", "X-Reload-Triggers") | ("Service", "ExecReload") => {
            if new.is_some() {
              action = Some(ServiceAction::Reload);
            }
          },
          // A restart-worthy change takes precedence over reload-only changes.
          _ => return self.restart_policy(dir, socket).map(Some),
        }
      }
    }

    Ok(action)
  }

  fn restart_policy(&self, dir: &Path, socket: &str) -> Result<ServiceAction> {
    if self.flag("Service", "X-ReloadIfChanged", false) {
      return Ok(ServiceAction::Reload);
    }
    if !self.flag("Service", "X-RestartIfChanged", true)
      || self.flag("Unit", "RefuseManualStop", false)
      || self.flag("Unit", "X-OnlyManualStart", false)
    {
      return Ok(ServiceAction::Skip);
    }
    if !self.flag("Service", "X-StopIfChanged", true) {
      return Ok(ServiceAction::Restart);
    }

    if !self.flag("Service", "X-NotSocketActivated", false) {
      let mut sockets = self
        .get("Service", "Sockets")
        .into_iter()
        .flatten()
        .flat_map(|s| s.split_whitespace())
        .peekable();
      if sockets.peek().is_none()
        && present(&dir.join(format!("{socket}.socket")))?
      {
        return Ok(ServiceAction::SocketActivate);
      }
      for name in sockets {
        if name.contains('/') || !name.ends_with(".socket") {
          bail!("invalid socket name: {name}");
        }
        if present(&dir.join(name))? {
          return Ok(ServiceAction::SocketActivate);
        }
      }
    }

    Ok(ServiceAction::StopThenStart)
  }
}

#[cfg(test)] mod tests;
