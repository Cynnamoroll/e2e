//! What an instance is on disk: `<root>/run/<instance>`, with its socket, its apps, and the report of its last crash.

use super::socket::Control;
use crate::call::Call;
use crate::types::{DriverErrorCode, DriverFailure, Outcome};
use std::fs::Metadata;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A report starts with what happened and goes on with the engine's log, which has everything that was typed.
const REPORT_HEAD: u64 = 4 * 1024;

/// What the engine takes for a name, less the ones that read as an option, a hidden file, or a window's id.
pub fn is_name(name: &str) -> bool {
    let starts = name.starts_with(|char: char| char.is_ascii_alphanumeric() || char == '_');
    let clean = name.chars().all(|char| char.is_ascii_alphanumeric() || matches!(char, '_' | '-' | '.'));
    starts && clean && !name.chars().all(|char| char.is_ascii_digit()) && name.len() <= 64
}

/// An Android package, which the CLI and a path can take as it is.
pub fn is_package(package: &str) -> bool {
    let segment =
        |segment: &str| segment.starts_with(|char: char| char.is_ascii_alphabetic()) && segment.chars().all(|char| char.is_ascii_alphanumeric() || char == '_');
    package.contains('.') && package.split('.').all(segment)
}

pub struct Instances {
    root: PathBuf,
}

impl Instances {
    /// Where the CLI keeps them.
    pub fn of_user() -> Outcome<Self> {
        let named = std::env::var_os("DROIDSIM_ROOT").filter(|root| !root.is_empty()).map(PathBuf::from);
        let root = named.or_else(|| std::env::home_dir().map(|home| home.join(".apksim")));
        root.map(Self::at)
            .ok_or_else(|| DriverFailure::engine("this user has no home directory, so there are no apksim instances").with_hint("set DROIDSIM_ROOT"))
    }

    /// The server in the app takes a name that is no whole path for a socket that is no file, where this driver cannot dial.
    pub fn at(root: PathBuf) -> Self {
        Self { root: std::path::absolute(&root).unwrap_or(root) }
    }

    fn runs(&self) -> PathBuf {
        self.root.join("run")
    }

    fn names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.runs()).into_iter().flatten().flatten();
        let mut names: Vec<String> = entries.filter_map(|entry| entry.file_name().into_string().ok()).filter(|name| is_name(name)).collect();
        names.sort();
        names
    }

    /// The instances there are, and whether an app runs in each. One that another user could have put there is left out.
    pub fn found(&self, call: &Call) -> Outcome<Vec<(String, bool)>> {
        let instances: Vec<Instance> =
            self.names().iter().filter_map(|name| self.instance(name, call).ok()).filter(|instance| instance.directory.is_dir()).collect();
        std::thread::scope(|scope| {
            let asked: Vec<_> = instances.iter().map(|instance| (instance, scope.spawn(|| instance.control().answers(call)))).collect();
            asked.into_iter().map(|(instance, answer)| Ok((instance.name.clone(), answer.join().unwrap_or(Ok(false))?))).collect()
        })
    }

    /// One instance, which need not exist: the first install creates it. Whoever can write in its directory can stand in for
    /// the engine, and read all that is typed.
    pub fn instance(&self, name: &str, call: &Call) -> Outcome<Instance> {
        let refuse = |path: &Path, why: &str| {
            DriverFailure::invalid_config(format!("{}: {} {why}, so it is not used", call.label(), path.display()))
                .with_hint("apksim instances belong to one user: take the others' access away with `chmod go-w`, or remove it and install the app again")
        };
        let directory = self.runs().join(name);
        for (path, seen) in [
            (self.root.clone(), std::fs::metadata(&self.root)),
            (self.runs(), std::fs::metadata(self.runs())),
            (directory.clone(), directory.symlink_metadata()),
        ] {
            match seen {
                Ok(seen) if seen.is_symlink() => return Err(refuse(&path, "is a link")),
                Ok(seen) if !seen.is_dir() => return Err(refuse(&path, "is no directory")),
                Ok(seen) if !is_own(&seen) => return Err(refuse(&path, "belongs to another user or can be written by others")),
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(DriverFailure::engine(format!("{}: could not look at {}: {error}", call.label(), path.display()))),
            }
        }
        // A Mac's disk finds `Demo` for `demo`, while the engine keeps the two apart.
        let names = self.names();
        if directory.exists()
            && !names.iter().any(|other| other == name)
            && let Some(other) = names.iter().find(|other| other.eq_ignore_ascii_case(name))
        {
            return Err(DriverFailure::invalid_config(format!("{}: there is no apksim instance {name}, but one named {other}", call.label()))
                .with_hint(format!("write {}", super::id_of(other))));
        }
        Ok(Instance { name: name.to_owned(), directory })
    }
}

fn is_own(seen: &Metadata) -> bool {
    // SAFETY: takes nothing and cannot fail.
    let user = unsafe { libc::geteuid() };
    seen.uid() == user && seen.mode() & 0o022 == 0
}

pub struct Instance {
    pub name: String,
    pub directory: PathBuf,
}

/// Which crash report was the last one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Report(Option<(SystemTime, u64, u64)>);

impl Instance {
    pub fn control(&self) -> Control {
        Control::new(self.directory.join("control.sock"))
    }

    /// Where this driver's server listens while it runs in the app of the instance.
    pub fn server_socket(&self) -> PathBuf {
        self.directory.join("e2e.sock")
    }

    /// Where an app is installed.
    pub fn app(&self, package: &str) -> Option<PathBuf> {
        let entries = std::fs::read_dir(self.directory.join("data").join("app")).ok()?;
        // A package has no `-`, and what follows the first one is random.
        let is_its =
            |path: &PathBuf| path.file_name().and_then(|name| name.to_str()).and_then(|name| name.split_once('-')).is_some_and(|(name, _)| name == package);
        entries.flatten().map(|entry| entry.path()).find(|path| is_its(path) && path.join("base.apk").is_file())
    }

    pub fn require_app(&self, package: &str, call: &Call) -> Outcome<PathBuf> {
        if !is_package(package) {
            return Err(DriverFailure::invalid_argument(format!("{}: \"{package}\" is no Android package", call.label())));
        }
        self.app(package).ok_or_else(|| {
            DriverFailure::new(DriverErrorCode::AppNotInstalled, format!("{}: {package} is not installed in {}", call.label(), super::id_of(&self.name)))
                .with_hint("each apksim instance has its own apps: install the APK in this one")
        })
    }

    /// Empties what the app keeps, and leaves the directories the engine made for it.
    pub fn clear_data(&self, package: &str) -> std::io::Result<()> {
        let data = self.directory.join("data");
        for directory in [data.join("data").join(package), data.join("user_de").join("0").join(package)] {
            // What a link on the way leads to is no part of the instance.
            if let Some(link) = directory.ancestors().take_while(|path| *path != self.directory).find(|path| path.is_symlink()) {
                return Err(std::io::Error::other(format!("{} is a link", link.display())));
            }
            let entries = match std::fs::read_dir(&directory) {
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                entries => entries?,
            };
            for entry in entries {
                let entry = entry?;
                // A link is removed, and what it leads to stays.
                if entry.file_type()?.is_dir() { std::fs::remove_dir_all(entry.path())? } else { std::fs::remove_file(entry.path())? }
            }
        }
        Ok(())
    }

    pub fn crash_report(&self) -> PathBuf {
        self.directory.join("last_crash.txt")
    }

    pub fn last_report(&self) -> Report {
        let seen = std::fs::metadata(self.crash_report()).ok();
        Report(seen.and_then(|seen| Some((seen.modified().ok()?, seen.len(), seen.ino()))))
    }

    /// Why the app crashed, from the head of the report. The rest of it repeats what was typed.
    pub fn crash_reason(&self) -> Option<String> {
        let mut head = Vec::new();
        std::fs::File::open(self.crash_report()).ok()?.take(REPORT_HEAD).read_to_end(&mut head).ok()?;
        let head = String::from_utf8_lossy(&head);
        let reason = head.lines().take_while(|line| !line.starts_with("-----")).find_map(|line| line.strip_prefix("reason:"))?.trim().to_owned();
        (!reason.is_empty()).then_some(reason)
    }
}
