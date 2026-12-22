//! Finds a newer Khana on GitHub and puts it in the place of this one.

use std::env;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::shell;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const NEWEST: &str = "https://api.github.com/repos/Serajian/khana/releases/latest";
const FILES: &str = "https://github.com/Serajian/khana/releases/download/";
const PAGES: &str = "https://github.com/Serajian/khana/releases/tag/";
const ARCH: &str = env::consts::ARCH;
/// Next to the old version, because a file can only be swapped in one step on the same disk.
const DESK: &str = ".khana-update";

const HELD: &str = "macOS does not let Khana replace itself. Allow it in System Settings under \
    Privacy & Security, App Management, or put the new version in its place by hand.";

/// How this Khana was installed. One that somebody has built is not updated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// `Khana.app` on a Mac.
    App(PathBuf),
    /// The file of an AppImage.
    Image(PathBuf),
    /// The folder that has `bin/khana` and `share` from the archive for Linux.
    Folder(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    /// The page that tells what is new.
    pub page: String,
    /// The address of the file for this computer.
    file: String,
    sha256: String,
}

impl Release {
    /// Whether this is still news. The user can have installed it by hand.
    pub fn is_newer(&self) -> bool {
        newer(&self.version, VERSION).unwrap_or(false)
    }
}

fn newer(version: &str, own: &str) -> Result<bool> {
    let number =
        |text: &str| -> Result<Vec<u64>> { Ok(text.split('.').map(str::parse).collect::<Result<_, _>>()?) };
    Ok(number(version)? > number(own)?)
}

/// Where the running Khana is installed.
pub fn place() -> Option<Place> {
    let path = |name| env::var_os(name).map(PathBuf::from);
    place_of(&env::current_exe().ok()?, path("APPIMAGE").zip(path("APPDIR")))
}

/// `image` is the file of an AppImage and the folder where it is open.
fn place_of(program: &Path, image: Option<(PathBuf, PathBuf)>) -> Option<Place> {
    // A terminal in another AppImage passes that one's names on.
    if let Some((file, _)) = image.filter(|it| program.starts_with(&it.1)) {
        return Some(Place::Image(file));
    }
    if program.ends_with("Contents/MacOS/khana") {
        let app = program.ancestors().nth(3)?;
        return (app.extension()? == "app").then(|| Place::App(app.into()));
    }
    let home = program.ancestors().nth(2).filter(|_| program.ends_with("bin/khana"))?;
    // Only our archive puts the licenses there.
    home.join("share/licenses/khana").is_dir().then(|| Place::Folder(home.into()))
}

/// The newest release, if it is newer than this Khana. GitHub learns nothing but the question.
pub fn newest(place: &Place) -> Result<Option<Release>> {
    read(&String::from_utf8(fetch(NEWEST, 20)?)?, place, VERSION)
}

fn read(answer: &str, place: &Place, own: &str) -> Result<Option<Release>> {
    let answer: Value = serde_json::from_str(answer)?;
    let tag = answer["tag_name"].as_str().context("the answer has no version")?;
    let version = tag.trim_start_matches('v');
    if !newer(version, own)? {
        return Ok(None);
    }
    let name = match place {
        Place::App(_) => format!("Khana-{version}-macos-{ARCH}.zip"),
        Place::Image(_) => format!("Khana-{version}-{ARCH}.AppImage"),
        Place::Folder(_) => format!("khana-{version}-linux-{ARCH}.tar.gz"),
    };
    let file = format!("{FILES}{tag}/{name}");
    let files = answer["assets"].as_array().map_or(&[][..], Vec::as_slice);
    let found = files.iter().find(|it| it["browser_download_url"] == file.as_str());
    let sha256 = found.and_then(|it| it["digest"].as_str()?.strip_prefix("sha256:"));
    let sha256 = sha256.with_context(|| format!("{tag} has no {name} that can be checked"))?.to_string();
    Ok(Some(Release { version: version.into(), page: format!("{PAGES}{tag}"), file, sha256 }))
}

/// Gets a release and puts it in the place of this Khana, which goes on until it is started again.
pub fn install(place: &Place, release: &Release) -> Result<()> {
    if place.path().components().any(|part| part.as_os_str() == "AppTranslocation") {
        // A Mac runs a new app from a copy that cannot be changed.
        bail!("Move Khana to the Applications folder and open it from there first.");
    }
    put(place, &fetch(&release.file, 900)?, release)
}

fn put(place: &Place, archive: &[u8], release: &Release) -> Result<()> {
    ensure!(fingerprint(archive) == release.sha256, "The download is damaged.");
    place.clean();
    let desk = place.desk();
    fs::create_dir(&desk).with_context(|| format!("{} cannot be written", desk.display()))?;
    let done = place.swap(&desk, archive, &release.version);
    if done.is_err() || !matches!(place, Place::App(_)) {
        place.clean();
    }
    done
}

impl Place {
    fn path(&self) -> &Path {
        match self {
            Place::App(path) | Place::Image(path) | Place::Folder(path) => path,
        }
    }

    /// What starts the new version.
    pub fn start(&self) -> PathBuf {
        match self {
            Place::App(path) | Place::Image(path) => path.clone(),
            Place::Folder(home) => home.join("bin/khana"),
        }
    }

    fn desk(&self) -> PathBuf {
        match self {
            Place::Folder(home) => home.join(DESK),
            Place::App(path) | Place::Image(path) => path.with_file_name(DESK),
        }
    }

    /// Takes away what the last update has left. On a Mac that is the old app, which was still
    /// running when it was replaced.
    pub fn clean(&self) {
        let desk = self.desk();
        if let Err(error) = fs::remove_dir_all(&desk)
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!("khana: {}: {error}", desk.display());
        }
    }

    fn swap(&self, desk: &Path, archive: &[u8], version: &str) -> Result<()> {
        let file = desk.join("download");
        fs::write(&file, archive)?;
        match self {
            Place::Image(old) => {
                fs::set_permissions(&file, Permissions::from_mode(0o755))?;
                starts(&file, version)?;
                fs::rename(&file, old)?;
            }
            Place::Folder(home) => {
                run(Command::new("tar")
                    .arg("-xzf")
                    .arg(&file)
                    .args(["--strip-components=1", "-C"])
                    .arg(desk))?;
                let program = desk.join("bin/khana");
                starts(&program, version)?;
                run(Command::new("cp").arg("-R").arg(desk.join("share")).arg(home))?;
                fs::rename(program, home.join("bin/khana"))?;
            }
            Place::App(app) => {
                run(Command::new("ditto").args(["-x", "-k"]).args([&file, desk]))?;
                let (new, old) = (desk.join("Khana.app"), desk.join("old.app"));
                starts(&new.join("Contents/MacOS/khana"), version)?;
                fs::rename(app, &old).context(HELD)?;
                fs::rename(&new, app).inspect_err(|_| {
                    let _ = fs::rename(&old, app);
                })?;
            }
        }
        Ok(())
    }
}

/// Lets the new program say its version: then it is the right one and it runs on this computer.
fn starts(program: &Path, version: &str) -> Result<()> {
    let ask = || Command::new(program).arg("--version").stdin(Stdio::null()).output();
    let mut answer = ask();
    for _ in 0..20 {
        // Another program that starts at this moment can still hold the file open.
        if !answer.as_ref().is_err_and(|error| error.kind() == io::ErrorKind::ExecutableFileBusy) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        answer = ask();
    }
    let answer = answer.context("The new version does not start on this computer")?;
    let (said, error) = (String::from_utf8_lossy(&answer.stdout), String::from_utf8_lossy(&answer.stderr));
    let right = said.trim() == format!("khana {version}");
    ensure!(right, "The new version does not start on this computer. {}{}", said.trim(), error.trim());
    Ok(())
}

fn fingerprint(archive: &[u8]) -> String {
    Sha256::digest(archive).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn fetch(address: &str, seconds: u32) -> Result<Vec<u8>> {
    let seconds = seconds.to_string();
    let mut command = match shell::find("curl", &[]) {
        Some(curl) => {
            let mut command = shell::command(curl);
            command.args(["-sSfL", "--proto", "=https", "--connect-timeout", "20", "--max-time", &seconds]);
            command
        }
        // Ubuntu comes with this one only.
        None => {
            let mut command = shell::command("wget");
            command.args(["-nv", "-O", "-", "--timeout=20", "--tries=2"]);
            command
        }
    };
    run(command.arg(address))
}

fn run(command: &mut Command) -> Result<Vec<u8>> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output =
        command.stdin(Stdio::null()).output().with_context(|| format!("{name} could not be started"))?;
    ensure!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr).trim());
    Ok(output.stdout)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ui::tests::program;
    use std::fs;
    use std::process::Command;
    use tempfile::TempDir;

    fn answer(tag: &str, names: &[String]) -> String {
        let one = |name: &String| {
            format!(
                r#"{{"name":"{name}","browser_download_url":"{FILES}{tag}/{name}","digest":"sha256:{}"}}"#,
                "ab".repeat(32)
            )
        };
        let files: Vec<_> = names.iter().map(one).collect();
        format!(
            r#"{{"tag_name":"{tag}","html_url":"https://github.com/Serajian/khana/releases/tag/{tag}","assets":[{}]}}"#,
            files.join(",")
        )
    }

    fn image() -> Place {
        Place::Image("/x/Khana.AppImage".into())
    }

    #[test]
    fn only_an_installed_khana_is_updated() {
        let home = tempfile::tempdir().unwrap();
        let app = home.path().join("Khana.app");
        assert_eq!(place_of(&app.join("Contents/MacOS/khana"), None), Some(Place::App(app)));
        let image = home.path().join("Khana.AppImage");
        let inside = Path::new("/tmp/.mount/usr/bin/khana");
        let of = |folder: &str| Some((image.clone(), PathBuf::from(folder)));
        assert_eq!(place_of(inside, of("/tmp/.mount")), Some(Place::Image(image.clone())));
        assert_eq!(place_of(inside, of("/tmp/.other")), None, "started from a terminal in another AppImage");
        let program = home.path().join("bin/khana");
        assert_eq!(place_of(&program, None), None, "somebody has copied it there");
        fs::create_dir_all(home.path().join("share/licenses/khana")).unwrap();
        assert_eq!(place_of(&program, None), Some(Place::Folder(home.path().into())));
        assert_eq!(place_of(Path::new("/code/khana/target/release/khana"), None), None);
    }

    #[test]
    fn only_a_newer_version_counts() {
        let names = [format!("Khana-1.10.0-{ARCH}.AppImage")];
        let read = |own: &str| read(&answer("v1.10.0", &names), &image(), own).unwrap();
        assert_eq!(read("1.9.3").unwrap().version, "1.10.0");
        assert_eq!(read("1.10.0"), None);
        assert_eq!(read("2.0.0"), None);
    }

    #[test]
    fn every_kind_gets_its_own_file() {
        let names = [
            format!("Khana-0.2.0-macos-{ARCH}.zip"),
            format!("Khana-0.2.0-{ARCH}.AppImage"),
            format!("khana-0.2.0-linux-{ARCH}.tar.gz"),
            "SHA256SUMS".into(),
        ];
        let text = answer("v0.2.0", &names);
        let places = [Place::App("/A/Khana.app".into()), image(), Place::Folder("/home/me/.local".into())];
        for (place, name) in places.iter().zip(&names) {
            let release = read(&text, place, "0.1.0").unwrap().unwrap();
            assert!(release.file.ends_with(name), "{}", release.file);
            assert_eq!(release.sha256, "ab".repeat(32));
        }
        // A release that is not complete, comes from elsewhere or has no fingerprint is not offered.
        assert!(read(&answer("v0.2.0", &[]), &image(), "0.1.0").is_err());
        assert!(read(&text.replace("Serajian", "somebody"), &image(), "0.1.0").is_err());
        assert!(read(&text.replace("sha256:", "md5:"), &image(), "0.1.0").is_err());
        assert!(read("{}", &image(), "0.1.0").is_err());
    }

    /// A program that only knows its version.
    fn script(version: &str) -> String {
        format!("#!/bin/sh\necho 'khana {version}'\n")
    }

    /// Nobody answers at its address.
    pub fn release(archive: &[u8]) -> Release {
        let sha256 = fingerprint(archive);
        Release { version: "1.0.0".into(), page: String::new(), file: "https://127.0.0.1:1/".into(), sha256 }
    }

    fn says(program: &Path) -> String {
        String::from_utf8(Command::new(program).arg("--version").output().unwrap().stdout).unwrap()
    }

    fn pack(folder: &TempDir, tool: &str, args: &[&str]) {
        assert!(Command::new(tool).args(args).current_dir(folder.path()).status().unwrap().success());
    }

    #[test]
    fn the_fingerprint_is_the_usual_one() {
        let known = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(fingerprint(b"abc"), known);
    }

    #[test]
    fn an_appimage_is_replaced_only_by_what_was_promised() {
        let folder = tempfile::tempdir().unwrap();
        let (old, new) = (folder.path().join("My Khana.AppImage"), script("1.0.0").into_bytes());
        program(&old, &script("0.1.0"));
        let good = release(&new);
        let place = Place::Image(old.clone());
        let error = put(&place, &new, &Release { sha256: "0".repeat(64), ..good.clone() }).unwrap_err();
        assert!(error.to_string().contains("damaged"), "{error}");
        assert!(put(&place, &new, &Release { version: "0.3.0".into(), ..good.clone() }).is_err());
        assert_eq!(says(&old), "khana 0.1.0\n");
        put(&place, &new, &good).unwrap();
        assert_eq!(says(&old), "khana 1.0.0\n");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1, "nothing is left behind");
    }

    #[test]
    fn a_folder_gets_the_program_and_what_belongs_to_it() {
        let (home, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        program(&home.path().join("bin/khana"), &script("0.1.0"));
        fs::create_dir_all(home.path().join("share/licenses/khana")).unwrap();
        fs::write(home.path().join("share/mine"), "mine").unwrap();
        let top = new.path().join("khana-1.0.0-linux-x");
        program(&top.join("bin/khana"), &script("1.0.0"));
        fs::create_dir_all(top.join("share/icons")).unwrap();
        fs::write(top.join("share/icons/khana.png"), "new icon").unwrap();
        pack(&new, "tar", &["-czf", "a.tar.gz", "khana-1.0.0-linux-x"]);
        let archive = fs::read(new.path().join("a.tar.gz")).unwrap();
        put(&Place::Folder(home.path().into()), &archive, &release(&archive)).unwrap();
        assert_eq!(says(&home.path().join("bin/khana")), "khana 1.0.0\n");
        assert_eq!(fs::read_to_string(home.path().join("share/icons/khana.png")).unwrap(), "new icon");
        assert_eq!(fs::read_to_string(home.path().join("share/mine")).unwrap(), "mine");
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 2, "nothing is left behind");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_app_is_replaced_as_a_whole() {
        let (home, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let app = home.path().join("Khana.app");
        program(&app.join("Contents/MacOS/khana"), &script("0.1.0"));
        fs::write(app.join("Contents/old"), "").unwrap();
        program(&new.path().join("Khana.app/Contents/MacOS/khana"), &script("1.0.0"));
        pack(&new, "ditto", &["-c", "-k", "--keepParent", "Khana.app", "a.zip"]);
        let archive = fs::read(new.path().join("a.zip")).unwrap();
        let place = Place::App(app.clone());
        let lock = |flag| pack(&home, "chflags", &[flag, "Khana.app"]);
        lock("uchg");
        let error = put(&place, &archive, &release(&archive)).unwrap_err();
        lock("nouchg");
        assert!(error.to_string().contains("App Management"), "{error}");
        assert_eq!(says(&app.join("Contents/MacOS/khana")), "khana 0.1.0\n");
        put(&place, &archive, &release(&archive)).unwrap();
        assert_eq!(says(&app.join("Contents/MacOS/khana")), "khana 1.0.0\n");
        assert!(!app.join("Contents/old").exists());
        // The old one still runs, so it goes only with the next start.
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 2);
        place.clean();
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
    }
}
