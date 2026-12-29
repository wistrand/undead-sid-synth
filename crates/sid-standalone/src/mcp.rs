//! SPIKE: `undead-sid --mcp FOLDER`: the tools for a model ([sid_mcp]) on stdin and
//! stdout, one JSON-RPC message a line, nothing else on stdout. Files are written only
//! into the folder given, under names the server makes.

use std::io::{BufRead, Write};
use std::path::PathBuf;

/// Where this run writes, and the folders of earlier runs beside it (none for a folder
/// the user gave): their files are read by name as this run's are, newest run first.
struct Folder {
    here: PathBuf,
    earlier: Vec<PathBuf>,
}

fn files(folder: &std::path::Path) -> Vec<(String, u64)> {
    std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|entry| Some((entry.file_name().to_str()?.to_string(), entry.metadata().ok().filter(|about| about.is_file())?.len()))).collect()
}

impl Folder {
    /// Where a file of that name is: this run's folder, or an earlier run's that has it.
    fn find(&self, name: &str) -> PathBuf {
        let here = self.here.join(name);
        if here.is_file() {
            return here;
        }
        self.earlier.iter().map(|folder| folder.join(name)).find(|path| path.is_file()).unwrap_or(here)
    }
}

impl sid_mcp::Host for Folder {
    fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.here.join(name);
        std::fs::write(&path, bytes).map_err(|error| format!("{} could not be written: {error}", path.display()))
    }

    fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.find(name)).map_err(|error| format!("{name} could not be read from the server's folder: {error}"))
    }

    fn place(&self, name: &str) -> String {
        self.find(name).display().to_string()
    }

    fn list(&mut self) -> Vec<(String, String, u64)> {
        let run = |folder: &PathBuf| folder.file_name().and_then(|name| name.to_str()).unwrap_or("").to_string();
        let mut all = Vec::new();
        for folder in self.earlier.iter().rev().chain([&self.here]) {
            all.extend(files(folder).into_iter().map(|(name, size)| (if self.earlier.is_empty() { String::new() } else { run(folder) }, name, size)));
        }
        all
    }
}

/// The server's own folder, where none is given: one for this user in the machine's
/// place for temporary files, made if it is not there and open to this user alone.
fn own_folder() -> Result<PathBuf, String> {
    let user: String = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).collect();
    let folder = std::env::temp_dir().join(if user.is_empty() { "undead-sid-mcp".to_string() } else { format!("undead-sid-mcp-{user}") });
    let mut make = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    match make.create(&folder) {
        Ok(()) => {}
        // There from an earlier run: a folder itself, not a link someone put in its place.
        Err(_) if std::fs::symlink_metadata(&folder).is_ok_and(|about| about.is_dir()) => {}
        Err(error) => return Err(format!("{} could not be made: {error}", folder.display())),
    }
    // A folder for this run inside it, so that one session's files are together and
    // apart from every other's: the day and time it began (UTC), and the process.
    let session = folder.join(session());
    make.create(&session).map_err(|error| format!("{} could not be made: {error}", session.display()))?;
    Ok(session)
}

/// A name for this run: `YYYYMMDD-HHMMSS-PID`, the time in UTC.
fn session() -> String {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    // The day as a date of the calendar, counted from 1970-03-01 in eras of 400 years.
    let days = (seconds / 86_400) as i64 + 719_468;
    let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * of_year + 2) / 153;
    let (day, month) = (of_year - (153 * month_from_march + 2) / 5 + 1, if month_from_march < 10 { month_from_march + 3 } else { month_from_march - 9 });
    let year = year_of_era + era * 400 + (month <= 2) as i64;
    let of_day = seconds % 86_400;
    format!("{year:04}{month:02}{day:02}-{:02}{:02}{:02}-{}", of_day / 3600, of_day / 60 % 60, of_day % 60, std::process::id())
}

/// Serves until stdin closes. `folder` is where rendered files go: one that exists, or
/// none for the server's own ([own_folder]).
pub fn serve(folder: Option<String>) -> ! {
    let own = folder.is_none();
    let folder = match folder {
        Some(given) => Some(PathBuf::from(given)).filter(|folder| folder.is_dir()).ok_or_else(|| "--mcp FOLDER needs a folder that exists; leave it out and the files go to a folder of the server's own".to_string()),
        None => own_folder(),
    };
    let folder = match folder {
        Ok(folder) => folder,
        Err(why) => {
            eprintln!("undead-sid: {why}");
            std::process::exit(2);
        }
    };
    let folder = folder.canonicalize().unwrap_or(folder);
    eprintln!("undead-sid: serving MCP on stdin and stdout, files go to {}", folder.display());
    // The runs before this one, newest first: the folders beside the server's own.
    let mut earlier: Vec<PathBuf> = if own { folder.parent().and_then(|parent| std::fs::read_dir(parent).ok()).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| *path != folder && std::fs::symlink_metadata(path).is_ok_and(|about| about.is_dir())).collect() } else { Vec::new() };
    earlier.sort();
    earlier.reverse();
    // Counted on from every run's files, so that a name is one file wherever it is.
    let count = earlier.iter().chain([&folder]).flat_map(|folder| files(folder)).filter_map(|(name, _)| sid_mcp::number_of(&name)).max().unwrap_or(0);
    let mut server = sid_mcp::Server::new(count);
    let mut host = Folder { here: folder, earlier };
    let (stdin, stdout) = (std::io::stdin(), std::io::stdout());
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if let Some(reply) = server.line(&line, &mut host) {
            let mut out = stdout.lock();
            if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
                break;
            }
        }
    }
    std::process::exit(0);
}
