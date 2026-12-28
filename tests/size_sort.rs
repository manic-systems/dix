#![cfg(feature = "cli")]

use std::{
  fs,
  path::Path,
  process::{
    Command,
    Output,
  },
};

use serde_json::json;

fn snapshot(path: &Path, salt: usize, packages: &[(&str, &str, u64)]) {
  let closure = packages
    .iter()
    .enumerate()
    .map(|(i, (name, version, kib))| {
      let hash = salt + i;
      json!({
        "path": format!("/nix/store/{hash:032x}-{name}-{version}"),
        "narSize": kib * 1024,
      })
    })
    .collect::<Vec<_>>();
  fs::write(
    path,
    json!({
      "version": 1,
      "path": "/nix/store/00000000000000000000000000000000-system",
      "closure": closure,
      "selected": [],
    })
    .to_string(),
  )
  .unwrap();
}

fn run(old: &Path, new: &Path, args: &[&str]) -> Output {
  Command::new(env!("CARGO_BIN_EXE_dix"))
    .args(["--color", "never", "diff"])
    .args([old, new])
    .args(args)
    .output()
    .unwrap()
}

fn rows(out: &Output) -> Vec<String> {
  assert!(
    out.status.success(),
    "{}",
    String::from_utf8_lossy(&out.stderr)
  );
  String::from_utf8_lossy(&out.stdout)
    .lines()
    .filter(|line| line.starts_with('['))
    .map(|line| line.split_whitespace().nth(1).unwrap().to_owned())
    .collect()
}

#[test]
fn size_sort_orders_snapshot_cli_rows_and_keeps_default_json_and_filters() {
  let dir = tempfile::tempdir().unwrap();
  let old = dir.path().join("old.json");
  let new = dir.path().join("new.json");
  snapshot(&old, 1, &[
    ("alpha-grow", "1", 1024),
    ("zeta-shrink", "1", 8192),
    ("bravo-tie", "1", 1024),
    ("charlie-tie", "1", 3072),
    ("old-largest", "1", 10240),
    ("tiny-hidden", "1", 1024),
  ]);
  snapshot(&new, 100, &[
    ("alpha-grow", "2", 2048),
    ("zeta-shrink", "2", 1024),
    ("bravo-tie", "2", 3072),
    ("charlie-tie", "2", 1024),
    ("new-mid", "1", 4096),
    ("tiny-hidden", "1", 1536),
  ]);
  let default = run(&old, &new, &[]);
  assert_eq!(rows(&default), [
    "alpha-grow",
    "bravo-tie",
    "charlie-tie",
    "zeta-shrink",
    "new-mid",
    "old-largest",
  ]);
  assert_eq!(
    default.stdout,
    run(&old, &new, &["--sort", "grouped"]).stdout
  );

  let size = run(&old, &new, &["--sort", "size"]);
  assert_eq!(rows(&size), [
    "old-largest",
    "zeta-shrink",
    "new-mid",
    "bravo-tie",
    "charlie-tie",
    "alpha-grow",
  ]);
  assert!(String::from_utf8_lossy(&size.stdout).contains("1 hidden"));

  let full = run(&old, &new, &["--sort", "size", "--full"]);
  let mut expected = rows(&size);
  expected.push("tiny-hidden".to_owned());
  assert_eq!(rows(&full), expected);
  assert_eq!(
    rows(&run(&old, &new, &[
      "--sort",
      "size",
      "--min-size-delta",
      "1KiB"
    ])),
    expected
  );

  assert_eq!(
    run(&old, &new, &["--output", "json"]).stdout,
    run(&old, &new, &["--output", "json", "--sort", "size"]).stdout
  );
  assert_eq!(
    run(&old, &new, &["--sort", "size", "--exit-code"])
      .status
      .code(),
    Some(1)
  );
  let quiet = run(&old, &new, &["--sort", "size", "--quiet"]);
  assert_eq!(quiet.status.code(), Some(1));
  assert_eq!(quiet.stdout, b"");
}
