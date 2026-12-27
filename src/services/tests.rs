use ServiceAction::{
  Reload,
  Restart,
  Skip,
  SocketActivate,
  StopThenStart,
};
use tempfile::{
  TempDir,
  tempdir,
};

use super::*;

fn generation(files: &[(&str, &str)]) -> Result<TempDir> {
  let root = tempdir()?;
  let dir = root.path().join(UNIT_DIR);
  fs::create_dir_all(&dir)?;
  for (name, contents) in files {
    let file = dir.join(name);
    fs::create_dir_all(file.parent().unwrap())?;
    fs::write(file, contents)?;
  }

  Ok(root)
}

#[test]
fn policy_applies_only_to_restart_worthy_changes() -> Result<()> {
  let old = generation(&[(
    "app.service",
    "[Unit]
     Description=old
     [Service]
     ExecStart=/old
     ExecReload=/reload",
  )])?;
  for (definition, expected) in [
    (
      "[Service]
       ExecStart=/old
       [Install]
       WantedBy=new.target",
      None,
    ),
    (
      "[Service]
       ExecStart=/old
       ExecReload=/new",
      Some(Reload),
    ),
    (
      "[Unit]
       X-Reload-Triggers=/conf
       [Service]
       ExecStart=/old",
      Some(Reload),
    ),
    (
      "[Unit]
       X-Reload-Triggers=/conf
       [Service]
       ExecStart=/new",
      Some(StopThenStart),
    ),
    (
      "[Service]
       ExecStart=/new
       X-RestartIfChanged=no
       X-ReloadIfChanged=on",
      Some(Reload),
    ),
    (
      "[Service]
       ExecStart=/new
       X-RestartIfChanged=false",
      Some(Skip),
    ),
    (
      "[Unit]
       RefuseManualStop=yes
       [Service]
       ExecStart=/new",
      Some(Skip),
    ),
    (
      "[Unit]
       X-OnlyManualStart=1
       [Service]
       ExecStart=/new",
      Some(Skip),
    ),
    (
      "[Service]
       ExecStart=/new
       X-StopIfChanged=0",
      Some(Restart),
    ),
  ] {
    let new = generation(&[("app.service", definition)])?;
    let actions = diff_services(old.path(), new.path())?;
    assert_eq!(
      actions.get("app.service").copied(),
      expected,
      "{definition}"
    );
  }

  Ok(())
}

#[test]
fn instance_overrides_follow_sorted_template_dropins() -> Result<()> {
  let old = generation(&[
    (
      "job@.service",
      "[Service]
       ExecStart=/old",
    ),
    ("jobs.target.wants/job@a.service", ""),
    (
      "job@b.service.d/local.conf",
      "[Service]
       ExecStart=
       ExecStart=/local",
    ),
    (
      "job@c.service.d/local.conf",
      "[Service]
       ExecStart=/removed",
    ),
  ])?;
  let new = generation(&[
    (
      "job@.service",
      "[Service]
       ExecStart=/new",
    ),
    (
      "job@.service.d/20.conf",
      "[Service]
       ExecStart=
       ExecStart=/final",
    ),
    (
      "job@.service.d/10.conf",
      "[Service]
       ExecStart=/other",
    ),
    (
      "job@b.service.d/local.conf",
      "[Service]
       ExecStart=
       ExecStart=/local",
    ),
    ("job.socket", ""),
  ])?;
  assert_eq!(
    diff_services(old.path(), new.path())?,
    BTreeMap::from([("job@a.service".into(), SocketActivate)])
  );
  assert_eq!(
    diff_active_services(old.path(), new.path(), ["job@manual.service"])?,
    BTreeMap::from([("job@manual.service".into(), SocketActivate)])
  );
  let equivalent = generation(&[(
    "job@.service",
    "[Service]
     ExecStart=/final",
  )])?;
  assert!(
    diff_active_services(
      new.path(),
      equivalent.path(),
      ["job@manual.service"]
    )?
    .is_empty()
  );

  Ok(())
}

#[test]
fn explicit_sockets_and_opt_out() -> Result<()> {
  let old = generation(&[("one.service", ""), ("two.service", "")])?;
  let new = generation(&[
    (
      "one.service",
      "[Service]
       Sockets=missing.socket shared.socket",
    ),
    (
      "two.service",
      "[Service]
       X-NotSocketActivated=yes",
    ),
    ("two.socket", ""),
    ("shared.socket", ""),
  ])?;
  assert_eq!(
    diff_services(old.path(), new.path())?,
    BTreeMap::from([
      ("one.service".into(), SocketActivate),
      ("two.service".into(), StopThenStart)
    ])
  );

  Ok(())
}

#[test]
fn invalid_inputs_are_not_empty_diffs() -> Result<()> {
  let old = generation(&[(
    "bad.service",
    "[Service]
     ExecStart=/old",
  )])?;
  let new = generation(&[("bad.service", "[Service")])?;
  assert!(diff_services(old.path(), new.path()).is_err());
  assert!(diff_services(old.path(), tempdir()?.path()).is_err());
  assert!(
    diff_active_services(old.path(), old.path(), ["../bad.service"]).is_err()
  );

  Ok(())
}

#[cfg(unix)]
#[test]
fn discovery_ignores_aliases_masks_and_removals() -> Result<()> {
  use std::os::unix::fs::symlink;

  let old = generation(&[
    (
      "app.service",
      "[Service]
       Environment=A=1
       Environment=B=2",
    ),
    (
      "masked.service",
      "[Service]
       ExecStart=/old",
    ),
    (
      "gone.service",
      "[Service]
       ExecStart=/old",
    ),
  ])?;
  let new = generation(&[
    (
      "app.service",
      "[Service]
       Environment=A=3
       Environment=B=2",
    ),
    (
      "added.service",
      "[Service]
       ExecStart=/new",
    ),
  ])?;
  for root in [&old, &new] {
    symlink(
      "app.service",
      root.path().join(UNIT_DIR).join("alias.service"),
    )?;
  }
  symlink(
    "/dev/null",
    new.path().join(UNIT_DIR).join("masked.service"),
  )?;
  assert_eq!(
    diff_services(old.path(), new.path())?,
    BTreeMap::from([("app.service".into(), StopThenStart)])
  );

  Ok(())
}
