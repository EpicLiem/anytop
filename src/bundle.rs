//! The Python watcher, its templates and the agent skill, so an installed binary needs no checkout.
use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

macro_rules! bundle {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_str!(concat!("../", $path)))),*]
    };
}
const FILES: &[(&str, &str)] = bundle![
    "docs/profiles.md",
    "docs/telemetry.md",
    "scripts/anytop_run.py",
    "scripts/anytop_watch.py",
    "templates/command.json",
    "templates/dashboard.py",
    "templates/experiment.py",
    "templates/files.json",
    "templates/remote.json",
    "templates/reporter.py",
    "templates/status.json",
    "templates/sweep.json",
    "templates/task.sh",
    "templates/training.json",
];
const SKILL: &str = include_str!("../skills/anytop-dashboard/SKILL.md");

fn home() -> io::Result<PathBuf> {
    env::home_dir()
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("no home directory"))
}

/// Returns whether the file changed. Replaces it in one step: a running watcher may be reading it.
fn write(path: &Path, content: &str) -> io::Result<bool> {
    if fs::read(path).is_ok_and(|old| old == content.as_bytes()) {
        return Ok(false);
    }
    let error = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder).map_err(error)?;
    let part = folder.join(format!(".anytop-{}", std::process::id()));
    fs::write(&part, content)
        .and_then(|()| fs::rename(&part, path))
        .map_err(error)?;
    Ok(true)
}

/// Unpacks the bundled files. The path has no version, so generated dashboards survive upgrades.
pub fn files() -> io::Result<PathBuf> {
    let data = match env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        Some(path) if path.is_absolute() => path,
        _ => home()?.join(".local/share"),
    };
    let root = data.join("anytop");
    for (path, content) in FILES {
        write(&root.join(path), content)?;
    }
    Ok(root)
}

/// Runs a bundled script in place of this process where possible, so signals and exit codes match.
pub fn script(name: &str, command: &str, args: Vec<OsString>) -> io::Result<()> {
    let mut python = Command::new("python3");
    python
        .arg(files()?.join("scripts").join(name))
        .args(args)
        .env("ANYTOP_COMMAND", format!("anytop {command}"));
    if env::var_os("ANYTOP_BIN").is_none() {
        python.env("ANYTOP_BIN", env::current_exe()?);
    }
    #[cfg(unix)]
    let error = std::os::unix::process::CommandExt::exec(&mut python);
    #[cfg(not(unix))]
    let error = match python.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => error,
    };
    Err(if error.kind() == io::ErrorKind::NotFound {
        io::Error::other("this command needs python3 (3.9 or newer) on your PATH")
    } else {
        error
    })
}

/// Installs the skill where coding agents look for it.
pub fn skill() -> io::Result<()> {
    let home = home()?;
    files()?;
    for agents in [".agents", ".claude"] {
        if agents == ".claude" && !home.join(agents).is_dir() {
            continue;
        }
        let folder = home.join(agents).join("skills/anytop-dashboard");
        let file = folder.join("SKILL.md");
        if folder.is_symlink() || file.is_symlink() {
            println!("kept       {} (a link)", folder.display());
        } else if write(&file, SKILL)? {
            println!("installed  {}", file.display());
        } else {
            println!("up to date {}", file.display());
        }
    }
    println!("\nAsk your coding agent: make an anytop dashboard for this");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_script_and_template_is_bundled() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        for folder in ["scripts", "templates"] {
            for entry in fs::read_dir(root.join(folder)).unwrap() {
                let name = format!("{folder}/{}", entry.unwrap().file_name().to_str().unwrap());
                assert!(
                    name.contains("__pycache__") || FILES.iter().any(|(path, _)| *path == name),
                    "{name} is missing from FILES"
                );
            }
        }
    }
}
