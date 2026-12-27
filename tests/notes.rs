//! The program of Notes with real files, as the daemon runs it in the project folder.

use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

const MOST_NOTE: usize = (1 << 20) - (32 << 10);
const MOST_PIECE: u64 = 783_360;

/// The project folder, and the sw8shop home with the addon data that the daemon gives.
struct Project(PathBuf, PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        let _ = fs::remove_dir_all(&self.1);
    }
}

impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("sw8-notes-{}", uuid::Uuid::new_v4()));
        let home = std::env::temp_dir().join(format!("sw8-home-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(&home).unwrap();
        Self(root, home)
    }

    fn file(&self, path: &str) -> PathBuf {
        self.0.join("notes").join(path)
    }

    fn start(&self, action: &str) -> Child {
        let mut program = Command::new(env!("CARGO_BIN_EXE_sw8shop-notes"));
        program.arg(action).current_dir(&self.0).stdin(Stdio::piped()).stdout(Stdio::piped());
        program.env("SW8SHOP_HOME", &self.1).env("SW8SHOP_ADDON_DATA", self.1.join("addons/notes"));
        program.spawn().unwrap()
    }

    /// The JSON line, and what follows it.
    fn run(&self, action: &str, input: Value) -> Result<(Value, String), String> {
        let mut child = self.start(action);
        child.stdin.take().unwrap().write_all(json!({ "input": input }).to_string().as_bytes()).unwrap();
        answer(child)
    }

    /// `caller` is what the daemon puts in the request: `"user"` for the user, an object for an agent.
    fn allow(&self, caller: Value, target: &str) -> Result<(Value, String), String> {
        let mut child = self.start("allow");
        let request = json!({ "caller": caller, "input": { "target": target } });
        child.stdin.take().unwrap().write_all(request.to_string().as_bytes()).unwrap();
        answer(child)
    }

    fn list(&self) -> Result<Vec<String>, String> {
        self.run("list", Value::Null).map(|(head, _)| serde_json::from_value(head["paths"].clone()).unwrap())
    }

    /// The text and the revision.
    fn read(&self, path: &str) -> Result<(String, String), String> {
        let (head, text) = self.run("read", json!(path))?;
        Ok((text, head["revision"].as_str().unwrap().into()))
    }

    fn save(&self, path: &str, text: &str, revision: Option<&str>) -> Result<String, String> {
        let (head, _) = self.run("save", json!({ "path": path, "text": text, "revision": revision }))?;
        assert_eq!(head["path"], path);
        Ok(head["revision"].as_str().unwrap().into())
    }
}

fn answer(child: Child) -> Result<(Value, String), String> {
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let out = String::from_utf8(out.stdout).unwrap();
    let (head, rest) = out.split_once('\n').unwrap_or((&out, ""));
    let head: Value = serde_json::from_str(head).unwrap();
    match head["error"].as_str() {
        Some(code) => Err(code.into()),
        None => Ok((head, rest.into())),
    }
}

fn code<T>(code: &str) -> Result<T, String> {
    Err(code.into())
}

/// A symlink, and on Windows a junction for a folder.
fn link(target: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, at).unwrap();
    #[cfg(windows)]
    if target.is_dir() {
        let made = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(target).output().unwrap();
        assert!(made.status.success(), "{made:?}");
    } else {
        std::os::windows::fs::symlink_file(target, at).unwrap();
    }
}

fn read_only(path: &Path, yes: bool) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    #[cfg(unix)]
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, if yes { 0o444 } else { 0o604 });
    #[cfg(windows)]
    permissions.set_readonly(yes);
    fs::set_permissions(path, permissions).unwrap();
}

#[test]
fn notes_are_created_read_and_changed() {
    let p = Project::new();
    assert_eq!(p.list(), Ok(vec![]));
    assert_eq!(p.read("a.md"), code("not_found"));
    assert_eq!(p.save("a.md", "x", Some("0")), code("conflict"));
    assert!(!p.file("").exists(), "only a new note creates the folder");

    let text = "# Plan\r\n\u{feff}üç 🦆\n\n";
    let new = p.save("plans/2026/ölçü.md", text, None).unwrap();
    assert_eq!(fs::read(p.file("plans/2026/ölçü.md")).unwrap(), text.as_bytes(), "not one byte changed");
    assert_eq!(p.read("plans/2026/ölçü.md"), Ok((text.into(), new)));
    p.save("b.md", "", None).unwrap();
    p.save("B2.md", "b", None).unwrap();
    assert_eq!(p.list().unwrap(), ["B2.md", "b.md", "plans/2026/ölçü.md"]);
    assert_eq!(p.save("b.md", "lost", None), code("conflict"), "it exists");

    // The permissions stay. The revision comes back with the old content.
    let file = p.file("b.md");
    let (_, empty) = p.read("b.md").unwrap();
    read_only(&file, true);
    assert_eq!(p.save("b.md", "lost", Some(&empty)), code("invalid"), "read-only");
    assert_eq!(p.read("b.md"), Ok((String::new(), empty.clone())));
    read_only(&file, false);
    let one = p.save("b.md", "one", Some(&empty)).unwrap();
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&file).unwrap().permissions()) & 0o777,
        0o604
    );
    assert_ne!(one, empty);

    // Somebody else changes or deletes it.
    fs::write(&file, "theirs").unwrap();
    assert_eq!(p.save("b.md", "lost", Some(&one)), code("conflict"));
    assert_eq!(fs::read_to_string(&file).unwrap(), "theirs");
    let (_, theirs) = p.read("b.md").unwrap();
    fs::remove_file(&file).unwrap();
    assert_eq!(p.save("b.md", "lost", Some(&theirs)), code("conflict"));
    assert!(!file.exists());

    // With copy, a conflict saves the text next to the note.
    fs::write(&file, "theirs").unwrap();
    let mine = |revision: &str| json!({ "path": "b.md", "text": "mine", "revision": revision, "copy": true });
    for name in ["b copy.md", "b copy 2.md"] {
        let (head, _) = p.run("save", mine(&one)).unwrap();
        assert_eq!(head["path"], name);
        assert_eq!(p.read(name).unwrap(), ("mine".into(), head["revision"].as_str().unwrap().into()));
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), "theirs");
    let (_, now) = p.read("b.md").unwrap();
    assert_eq!(p.run("save", mine(&now)).unwrap().0["path"], "b.md", "no copy without a conflict");
    assert_eq!(p.list().unwrap(), ["B2.md", "b copy 2.md", "b copy.md", "b.md", "plans/2026/ölçü.md"]);
    assert!(
        fs::read_dir(p.file("")).unwrap().all(|f| !f.unwrap().file_name().to_string_lossy().starts_with('.'))
    );
}

#[test]
fn of_many_saves_one_wins() {
    let p = Project::new();
    for round in ["new", "old"] {
        let revision = (round == "old").then(|| p.read("a.md").unwrap().1);
        // Each text is another one, because the same text again keeps the revision.
        let texts: Vec<_> = (0..8).map(|n| format!("{round}{n}").repeat(50_000)).collect();
        let mut all: Vec<_> = texts.iter().map(|_| p.start("save")).collect();
        // All get their input together, so they save at the same time.
        std::thread::scope(|scope| {
            for (child, text) in all.iter_mut().zip(&texts) {
                let mut stdin = child.stdin.take().unwrap();
                let input = json!({ "input": { "path": "a.md", "text": text, "revision": revision } });
                scope.spawn(move || stdin.write_all(input.to_string().as_bytes()).unwrap());
            }
        });
        let results: Vec<_> = all.into_iter().map(answer).collect();
        let (won, lost): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
        assert_eq!((won.len(), lost), (1, vec![code("conflict"); 7]));
        assert_eq!(p.read("a.md").unwrap().1, won[0].as_ref().unwrap().0["revision"]);
    }
    // The content decides and not the time, so a save without a change makes nobody's revision old.
    let (text, revision) = p.read("a.md").unwrap();
    assert_eq!(p.save("a.md", &text, Some(&revision)), Ok(revision.clone()));
    assert!(p.save("a.md", "next", Some(&revision)).is_ok());
}

#[test]
fn nothing_outside_the_notes_is_reachable() {
    let p = Project::new();
    let outside = p.0.join("outside");
    fs::create_dir_all(outside.join("in")).unwrap();
    fs::write(outside.join("secret.md"), "secret").unwrap();

    // A linked notes folder is an error and not an empty list.
    link(&outside, &p.0.join("notes"));
    assert_eq!(p.list(), code("link"));
    assert_eq!(p.read("secret.md"), code("link"));
    assert_eq!(p.save("new.md", "x", None), code("link"));
    // A junction goes as a folder.
    fs::remove_file(p.0.join("notes")).or_else(|_| fs::remove_dir(p.0.join("notes"))).unwrap();

    let ok = p.save("ok.md", "ok", None).unwrap();
    link(&outside, &p.file("linked"));
    link(&outside.join("secret.md"), &p.file("link.md"));
    link(&outside.join("new.md"), &p.file("dangling.md"));
    fs::hard_link(outside.join("secret.md"), p.file("hard.md")).unwrap();
    fs::create_dir(p.file("folder.md")).unwrap();
    #[cfg(unix)]
    assert!(Command::new("mkfifo").arg(p.file("pipe.md")).status().unwrap().success());
    let pipe = cfg!(unix).then_some("pipe.md");
    let linked: Vec<_> = ["linked/secret.md", "link.md", "hard.md", "folder.md", "ok.md/a.md"]
        .into_iter()
        .chain(pipe)
        .collect();
    fs::write(p.file("text.txt"), "x").unwrap();
    fs::write(p.file(".hidden.md"), "x").unwrap();
    fs::write(p.file("latin.md"), [0xe7]).unwrap();
    fs::write(p.file("large.md"), vec![b'a'; MOST_NOTE + 1]).unwrap();
    assert_eq!(p.list().unwrap(), [".hidden.md", "large.md", "latin.md", "ok.md"]);

    let secret = "2bb80d537b1da3e38bd30361aa855686bde0eacd7162fef6a25fe97bf527a25b";
    for path in linked.iter().copied().chain(["latin.md", "large.md"]) {
        assert_eq!(p.read(path), code("invalid"), "{path}");
    }
    for path in &linked {
        assert_eq!(p.save(path, "lost", Some(secret)), code("invalid"), "{path}");
    }
    assert_eq!(p.save("linked/new.md", "lost", None), code("invalid"));
    assert_eq!(p.save("dangling.md", "lost", None), code("conflict"));

    let deep = format!("{}a.md", "d/".repeat(16));
    let absolute = outside.join("secret.md");
    for path in [
        "",
        "a",
        ".md",
        "../outside/secret.md",
        "a/../ok.md",
        "./ok.md",
        "a//b.md",
        "/ok.md",
        "ok.md/",
        &deep,
        absolute.to_str().unwrap(),
    ] {
        assert_eq!(p.read(path), code("invalid"), "{path:?}");
        assert_eq!(p.save(path, "lost", None), code("invalid"), "{path:?}");
    }
    p.save(".git/a.md", "x", None).unwrap();
    // Windows refuses both.
    if cfg!(unix) {
        p.save("a\nb\\c.md", "x", None).unwrap();
    } else {
        assert_eq!(p.save("a\\b.md", "x", None), code("invalid"));
        assert_eq!(p.save("a.md:stream", "x", None), code("invalid"));
    }

    // The copy of a note with the longest name still fits.
    let longest = format!("{}.md", "l".repeat(252));
    let first = p.save(&longest, "x", None).unwrap();
    fs::write(p.file(&longest), "theirs").unwrap();
    let mine = json!({ "path": longest, "text": "mine", "revision": first, "copy": true });
    assert_eq!(p.run("save", mine).unwrap().0["path"], format!("{} copy.md", "l".repeat(247)));
    assert_eq!(p.read(&format!("l{longest}")), code("failed"), "longer than file systems take");

    let full = "a".repeat(MOST_NOTE);
    assert_eq!(p.save("ok.md", &format!("{full}a"), Some(&ok)), code("invalid"));
    let ok = p.save("ok.md", &full, Some(&ok)).unwrap();
    assert_eq!(p.read("ok.md"), Ok((full, ok)));

    assert_eq!(fs::read_to_string(outside.join("secret.md")).unwrap(), "secret");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 2, "nothing new outside");
}

#[test]
fn files_are_read_in_parts_that_join() {
    let p = Project::new();
    fs::create_dir_all(p.file("trip")).unwrap();
    let bytes: Vec<u8> = (0..2 * MOST_PIECE + 5).map(|n| (n * 7 % 256) as u8).collect();
    fs::write(p.file("trip/photo.JPG"), &bytes).unwrap();
    fs::write(p.file("plot.svg"), "<svg/>").unwrap();
    fs::write(p.file("a.md"), "x").unwrap();
    fs::write(p.file("a.txt"), "x").unwrap();
    link(&p.file("plot.svg"), &p.file("link.png"));
    assert_eq!(p.list().unwrap(), ["a.md", "plot.svg", "trip/photo.JPG"]);

    let mut joined = String::new();
    let mut offset = 0;
    for next in [MOST_PIECE, 2 * MOST_PIECE, 2 * MOST_PIECE + 5, 2 * MOST_PIECE + 5] {
        let (head, piece) =
            p.run("part", json!({ "path": "notes/trip/photo.JPG", "offset": offset })).unwrap();
        assert_eq!((head["size"].as_u64(), head["next"].as_u64()), (Some(bytes.len() as u64), Some(next)));
        joined += &piece;
        offset = next;
    }
    assert_eq!(decode(&joined), bytes, "the pieces join into the file");
    for (text, base64) in [("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("", "")] {
        fs::write(p.file("plot.svg"), text).unwrap();
        assert_eq!(p.run("part", json!({ "path": "notes/plot.svg" })).unwrap().1, base64);
    }
    fs::write(p.file("../logo.png"), "foo").unwrap();
    assert_eq!(p.run("part", json!({ "path": "logo.png" })).unwrap().1, "Zm9v", "a picture outside notes/");

    let find = |path: &str| p.run("find", json!(path)).unwrap().0;
    assert_eq!(find("logo.png"), json!({ "path": "logo.png", "shown": true }));
    assert_eq!(find("notes/a"), json!({ "path": "notes/a.md", "shown": false }), "a link without .md");
    assert_eq!(find("notes"), json!({ "path": "notes", "shown": false }), "a folder");
    assert_eq!(find("notes/../logo.png"), json!({ "path": null, "shown": false }));

    for path in ["notes/link.png", "notes/a.md", "notes/a.txt", "../a.png", "notes/../logo.png", "/etc/a.png"]
    {
        assert_eq!(
            p.run("part", json!({ "path": path, "offset": 0 })).map(|_| ()),
            code("invalid"),
            "{path}"
        );
    }
    assert_eq!(p.run("part", json!({ "path": "notes/b.png" })).map(|_| ()), code("not_found"));
    assert_eq!(p.read("plot.svg"), code("invalid"), "an image is no note");
}

fn decode(text: &str) -> Vec<u8> {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let value = |c| DIGITS.iter().position(|&d| d == c).unwrap() as u32;
    let mut bytes = vec![];
    for four in text.as_bytes().chunks(4) {
        let digits: Vec<u32> = four.iter().filter(|&&c| c != b'=').map(|&c| value(c)).collect();
        let n = digits.iter().enumerate().fold(0, |n, (i, d)| n | d << (18 - 6 * i));
        bytes.extend((0..digits.len() - 1).map(|i| (n >> (16 - 8 * i)) as u8));
    }
    bytes
}

#[test]
fn a_linked_notes_folder_opens_only_to_the_target_the_user_allowed() {
    let p = Project::new();
    let vault = p.0.join("vault");
    fs::create_dir_all(vault.join("in")).unwrap();
    fs::write(vault.join("a.md"), "one").unwrap();
    link(&vault, &p.0.join("notes"));
    let target = fs::canonicalize(&vault).unwrap().to_string_lossy().into_owned();

    // Nothing opens before the yes, and an agent cannot give it.
    assert_eq!(p.list(), code("link"));
    assert_eq!(p.read("a.md"), code("link"));
    assert_eq!(p.allow(json!({ "name": "agent" }), &target), code("refused"));
    assert_eq!(p.allow(Value::Null, &target), code("refused"));
    // The yes names the target the user saw.
    assert_eq!(p.allow(json!("user"), "/elsewhere"), code("conflict"));
    assert!(p.allow(json!("user"), &target).is_ok());

    assert_eq!(p.list(), Ok(vec!["a.md".into()]));
    assert_eq!(p.read("a.md").map(|(text, _)| text), Ok("one".into()));
    assert!(p.save("b.md", "two", None).is_ok());
    // A link below the root stays refused.
    let elsewhere = p.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    link(&elsewhere, &vault.join("bad"));
    assert_eq!(p.read("bad/secret.md"), code("invalid"));

    // The root points elsewhere now: the yes is for the old target, so it is refused again.
    fs::remove_file(p.0.join("notes")).or_else(|_| fs::remove_dir(p.0.join("notes"))).unwrap();
    link(&elsewhere, &p.0.join("notes"));
    assert_eq!(p.list(), code("link"));
    assert_eq!(p.read("a.md"), code("link"));
}
