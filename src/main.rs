//! The program of the Notes addon: the Markdown files, images, videos, audio files and PDFs in `notes/` of
//! the project. A note can show and link to files elsewhere in the project, so `part` and `find` reach the
//! whole project, and the other actions only `notes/`.
//!
//! An action reads `{"input": ...}` on stdin and prints one line of JSON. `read` prints the text of the note
//! after that line, so the text needs no escapes on the way, and `part` a part of another file in base64.
//!
//! Every step opens one name inside an open folder and follows no link, so a folder that somebody
//! replaces with a link meanwhile leads nowhere. The notes folder itself may be a link, but only to the
//! folder that the user allowed, see `notes`.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    fmt::Display,
    fs::{self, File},
    io::{self, ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
};
use sw8_platform::folder::{Folder, Kind, links};
use uuid::Uuid;

const FOLDER: &str = "notes";
/// The UTF-8 bytes of one note. `read` prints the note after one line of JSON with its path, and the
/// daemon takes at most 1 MiB of output. A larger note could be saved but not read again.
const MOST_NOTE: usize = (1 << 20) - (32 << 10);
/// The list keeps a folder open for each level, so a deeper tree could use up the open files of the
/// program. Read and save take the same depth, so that every note they reach is in the list.
const MOST_PARTS: usize = 16;
/// The bytes of a file in one `part`. Base64 makes 4 of 3, and the daemon takes at most 1 MiB of output.
const MOST_PIECE: u64 = ((1 << 20) - (4 << 10)) / 4 * 3;
/// What the web view can show or play: images, videos, audio files and PDFs, as in Files.
const SHOWN: [&str; 30] = [
    "png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "ico", "heic", "heif", "tif", "tiff", "mp4",
    "m4v", "mov", "webm", "mp3", "m4a", "aac", "wav", "flac", "ogg", "oga", "opus", "weba", "aif", "aiff",
    "caf", "pdf",
];
/// File systems take at most 255 bytes in a name. A copy has to fit, or its text is lost.
const LONGEST_NAME: usize = 255;

/// An expected problem: an answer for the user, not a failed action.
struct Problem {
    code: &'static str,
    message: String,
}

type Result<T> = std::result::Result<T, Problem>;

fn problem(code: &'static str, message: impl Display) -> Problem {
    Problem { code, message: message.to_string() }
}

fn invalid(message: impl Display) -> Problem {
    problem("invalid", message)
}

fn conflict(message: impl Display) -> Problem {
    problem("conflict", message)
}

fn internal(message: impl Display) -> Problem {
    problem("failed", message)
}

fn main() {
    let action = std::env::args().nth(1).unwrap_or_default();
    let mut stdin = String::new();
    let out = match io::stdin().read_to_string(&mut stdin) {
        Ok(_) => answer(&action, &stdin),
        Err(e) => Err(internal(format!("the input: {e}"))),
    };
    let out = out.unwrap_or_else(|p| json!({ "error": p.code, "message": p.message }).to_string());
    if io::stdout().write_all(out.as_bytes()).is_err() {
        std::process::exit(1);
    }
}

/// `read` takes the path of a note in `notes/`. `save` takes also a text and the revision that was read, or
/// null for a new note, and with `copy` it saves a conflict as a new note next to it. `part` takes a path from
/// the project folder and the offset of the part, and gives the size of the file and the offset after the
/// part. `find` takes a path from the project folder, see there.
fn answer(action: &str, stdin: &str) -> Result<String> {
    let request: Value =
        serde_json::from_str(stdin).map_err(|e| invalid(format!("the input is not JSON: {e}")))?;
    let input = &request["input"];
    Ok(match action {
        "root" => root()?.to_string(),
        "allow" => allow(input, request["caller"] == "user")?.to_string(),
        "list" => json!({ "paths": list()? }).to_string(),
        "read" => {
            let path = input.as_str().ok_or_else(|| invalid("read needs the path of a note"))?;
            let (text, revision) = read(path)?;
            format!("{}\n{text}", json!({ "path": path, "revision": revision }))
        }
        "save" => {
            let (Some(path), Some(text)) = (input["path"].as_str(), input["text"].as_str()) else {
                return Err(invalid("save needs a path and a text"));
            };
            let (path, revision) = match save(path, text, input["revision"].as_str()) {
                Err(p) if p.code == "conflict" && input["copy"] == true => copy(path, text)?,
                saved => (path.to_owned(), saved?),
            };
            json!({ "path": path, "revision": revision }).to_string()
        }
        "part" => {
            let path = input["path"].as_str().ok_or_else(|| invalid("part needs the path of a file"))?;
            let offset = input["offset"].as_u64().unwrap_or(0);
            let (size, bytes) = part(path, offset)?;
            let next = offset + bytes.len() as u64;
            format!("{}\n{}", json!({ "size": size, "next": next }), base64(&bytes))
        }
        "find" => {
            let path = input.as_str().ok_or_else(|| invalid("find needs a path"))?;
            let found = find(path);
            let shown = found.as_deref().is_some_and(is_shown);
            json!({ "path": found, "shown": shown }).to_string()
        }
        "search" => {
            let text = input.as_str().ok_or_else(|| invalid("search needs the text to find"))?;
            search(text)?.to_string()
        }
        _ => return Err(invalid(format!("no action {action:?}"))),
    })
}

fn failed(path: &str, e: io::Error) -> Problem {
    match e.kind() {
        ErrorKind::NotFound => problem("not_found", format!("no note {path}")),
        ErrorKind::NotADirectory => invalid(format!("{path} is a link or leads through a file")),
        // A name that the system refuses.
        ErrorKind::InvalidInput => invalid(format!("{path}: {e}")),
        _ => internal(format!("{path}: {e}")),
    }
}

/// The folders and the file name of a note.
fn parts(path: &str, kind: fn(&str) -> bool) -> Result<(Vec<&str>, &str)> {
    let mut parts: Vec<&str> = path.split('/').collect();
    let too_deep = parts.len() > MOST_PARTS;
    let name = parts.pop().unwrap_or_default();
    if too_deep || !parts.iter().all(|part| is_name(part)) || !kind(name) {
        return Err(invalid(format!(
            "{path} is not a path in the notes folder of a kind that Notes reads or saves"
        )));
    }
    Ok((parts, name))
}

/// `..` would leave the notes folder. `.` would give a note a second path, and an empty part fails
/// only after a new note made the folders before it.
fn is_name(part: &str) -> bool {
    !matches!(part, "" | "." | "..")
}

/// A name of only `.md` would show as an empty row.
fn is_note(name: &str) -> bool {
    name.len() > ".md".len() && name.ends_with(".md")
}

/// An HTML file is shown as its page, read only. See the page of Notes.
fn is_page(name: &str) -> bool {
    matches!(extension(name), Some(end) if end.eq_ignore_ascii_case("html") || end.eq_ignore_ascii_case("htm"))
}

/// A stylesheet of a page, which the page reads to show it.
fn is_style(name: &str) -> bool {
    matches!(extension(name), Some(end) if end.eq_ignore_ascii_case("css"))
}

/// What `read` answers: a note, or a page and its stylesheet. Only notes can be saved.
fn is_readable(name: &str) -> bool {
    is_note(name) || is_page(name) || is_style(name)
}

/// The extension of a name with a stem, as in `a.html`.
fn extension(name: &str) -> Option<&str> {
    let (stem, end) = name.rsplit_once('.')?;
    (!stem.is_empty()).then_some(end)
}

/// Cameras write `.JPG`.
fn is_shown(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, end)| SHOWN.iter().any(|shown| end.eq_ignore_ascii_case(shown)))
}

/// The daemon runs the action in the project folder.
fn project() -> Result<Folder> {
    Folder::open(Path::new(".")).map_err(|e| internal(format!("the project folder: {e}")))
}

/// What the notes folder of the project is.
enum Notes {
    Missing,
    Folder,
    /// A link, with the real folder that it leads to.
    Link(PathBuf),
}

fn notes_kind() -> Result<Notes> {
    match project()?.info(FOLDER) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Notes::Missing),
        Err(e) => Err(failed(FOLDER, e)),
        Ok(info) if info.kind == Kind::Link => {
            let target = fs::canonicalize(FOLDER)
                .map_err(|e| invalid(format!("the notes folder is a link that leads nowhere: {e}")))?;
            Ok(Notes::Link(target))
        }
        Ok(_) => Ok(Notes::Folder),
    }
}

/// `None`: the project has no notes folder. A link is followed only to the folder that the user allowed for
/// this project, so a project cannot bring its own yes. The folder is opened once and used from there.
fn notes() -> Result<Option<Folder>> {
    match notes_kind()? {
        Notes::Missing => Ok(None),
        Notes::Folder => project()?.folder(FOLDER).map(Some).map_err(|e| failed(FOLDER, e)),
        Notes::Link(target) => {
            let shown = target.to_string_lossy().into_owned();
            if refused(&target)? {
                return Err(refusal(&shown));
            }
            if allowed_target()?.as_deref() != Some(shown.as_str()) {
                return Err(problem(
                    "link",
                    format!("The notes folder is a link to {shown}. The user allows it on the Notes page."),
                ));
            }
            open_real(&target).map(Some).map_err(|e| failed(FOLDER, e))
        }
    }
}

/// The folder at the real path `target`, following no link on the way, so that the path which was compared
/// is the folder that opens.
fn open_real(target: &Path) -> io::Result<Folder> {
    let invalid = |message| io::Error::new(ErrorKind::InvalidInput, message);
    let root = target.ancestors().last().unwrap_or(target);
    let mut dir = Folder::open(root)?;
    for part in target.strip_prefix(root).unwrap_or(target).components() {
        let Component::Normal(name) = part else {
            return Err(invalid("the target is not a real path"));
        };
        let name = name.to_str().ok_or_else(|| invalid("the target is not UTF-8"))?;
        dir = dir.folder(name)?;
    }
    Ok(dir)
}

/// The folder that `notes` allowed, see `allow`. It is kept outside the project, in the folder of the addon
/// data, which the daemon gives on this computer, and it names the project and its folder.
fn allowed_links() -> Result<Map<String, Value>> {
    let file = links_file()?;
    match fs::read(&file) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(Value::Object(links)) => Ok(links),
            _ => Err(internal(format!("{} is not a list of links", file.display()))),
        },
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(internal(format!("{}: {e}", file.display()))),
    }
}

fn links_file() -> Result<PathBuf> {
    let folder =
        env::var_os("SW8SHOP_ADDON_DATA").ok_or_else(|| internal("the addon data folder is not set"))?;
    Ok(PathBuf::from(folder).join("links.json"))
}

/// The project as this computer names it: its real path.
fn project_key() -> Result<String> {
    let project = fs::canonicalize(".").map_err(|e| internal(format!("the project folder: {e}")))?;
    Ok(project.to_string_lossy().into_owned())
}

fn allowed_target() -> Result<Option<String>> {
    let links = allowed_links()?;
    Ok(links.get(&project_key()?).and_then(Value::as_str).map(str::to_owned))
}

/// The sw8shop home, and what is in it or contains it, is never a notes folder.
fn refused(target: &Path) -> Result<bool> {
    let home = env::var_os("SW8SHOP_HOME").ok_or_else(|| internal("the sw8shop home is not set"))?;
    let home = fs::canonicalize(home).map_err(|e| internal(format!("the sw8shop home: {e}")))?;
    Ok(target.starts_with(&home) || home.starts_with(target))
}

fn refusal(target: &str) -> Problem {
    problem(
        "link",
        format!(
            "The notes folder links to {target}, which is or holds the sw8shop home. Notes does not open it."
        ),
    )
}

/// What the notes folder is, for the page and for the user on the command line.
fn root() -> Result<Value> {
    Ok(match notes_kind()? {
        Notes::Missing => json!({ "state": "none" }),
        Notes::Folder => json!({ "state": "folder" }),
        Notes::Link(target) => {
            let shown = target.to_string_lossy().into_owned();
            let state = if refused(&target)? {
                "refused"
            } else {
                match allowed_target()? {
                    Some(allowed) if allowed == shown => "folder",
                    Some(_) => "changed",
                    None => "link",
                }
            };
            json!({ "state": state, "target": shown })
        }
    })
}

/// The user allows the notes folder, which is a link to `input["target"]`: the target that the user saw.
/// Only a request of the user records it, and only while the link still points there.
fn allow(input: &Value, by_user: bool) -> Result<Value> {
    if !by_user {
        return Err(problem(
            "refused",
            "Only the user can allow a linked notes folder. The user allows it on the Notes page.",
        ));
    }
    let Notes::Link(target) = notes_kind()? else {
        return Err(invalid("the notes folder is not a link"));
    };
    let shown = target.to_string_lossy().into_owned();
    if input["target"].as_str() != Some(shown.as_str()) {
        return Err(conflict("The link changed. Look at the Notes page again."));
    }
    if refused(&target)? {
        return Err(refusal(&shown));
    }
    let mut links = allowed_links()?;
    links.insert(project_key()?, json!(shown));
    let file = links_file()?;
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|e| internal(format!("{}: {e}", folder.display())))?;
    }
    let text = Value::Object(links).to_string();
    let temporary = file.with_extension("json.tmp");
    fs::write(&temporary, text).map_err(|e| internal(format!("{}: {e}", temporary.display())))?;
    fs::rename(&temporary, &file).map_err(|e| internal(format!("{}: {e}", file.display())))?;
    Ok(json!({ "target": shown }))
}

fn list() -> Result<Vec<String>> {
    let mut found = vec![];
    if let Some(notes) = notes()? {
        add(notes, "", 1, &mut found)?;
    }
    found.sort();
    Ok(found)
}

fn add(dir: Folder, prefix: &str, depth: usize, found: &mut Vec<String>) -> Result<()> {
    let err = |e| failed(if prefix.is_empty() { FOLDER } else { prefix }, e);
    for (name, info) in dir.entries().map_err(err)? {
        // A name that is not Unicode shows replaced, and that name cannot be read or saved.
        if name.contains(char::REPLACEMENT_CHARACTER) {
            continue;
        }
        let path = format!("{prefix}{name}");
        if info.kind == Kind::Folder && depth < MOST_PARTS {
            match dir.folder(&name) {
                // It changed meanwhile, or the user cannot read it.
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::PermissionDenied
                    ) => {}
                inner => add(inner.map_err(err)?, &format!("{path}/"), depth + 1, found)?,
            }
        } else if info.kind == Kind::File
            && (is_note(&name) || is_page(&name) || is_shown(&name))
            && plain(&dir, &name).is_ok()
        {
            found.push(path);
        }
    }
    Ok(())
}

/// A regular file of its own. A hard link can share its content with a file outside.
fn plain(dir: &Folder, name: &str) -> io::Result<File> {
    let (file, info) = dir.file(name)?;
    if info.kind != Kind::File || links(&file)? != 1 {
        return Err(io::Error::new(ErrorKind::InvalidData, "not a regular file of its own"));
    }
    Ok(file)
}

/// The folder inside `dir` that holds the file of `path`. An empty name, `.` and `..` are refused.
fn inside<'a>(mut dir: Folder, path: &str, folders: impl IntoIterator<Item = &'a str>) -> Result<Folder> {
    for part in folders {
        dir = dir.folder(part).map_err(|e| failed(path, e))?;
    }
    Ok(dir)
}

/// The text and its revision.
fn read(path: &str) -> Result<(String, String)> {
    let (folders, name) = parts(path, is_readable)?;
    let dir = notes()?.ok_or_else(|| failed(path, ErrorKind::NotFound.into()))?;
    let (bytes, _) = content(&inside(dir, path, folders)?, name, path)?;
    let revision = revision(&bytes);
    // A text with replaced bytes would change them in the file at the next save.
    let text = String::from_utf8(bytes).map_err(|_| invalid(format!("{path} is not UTF-8 text")))?;
    Ok((text, revision))
}

fn revision(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn open(dir: &Folder, name: &str, path: &str) -> Result<File> {
    plain(dir, name).map_err(|e| match e.kind() {
        ErrorKind::InvalidData => invalid(format!("{path} is not a regular file of its own")),
        _ => failed(path, e),
    })
}

/// The content, and the file for its permissions.
fn content(dir: &Folder, name: &str, path: &str) -> Result<(Vec<u8>, File)> {
    let mut file = open(dir, name, path)?;
    let mut bytes = vec![];
    let read = (&mut file).take(MOST_NOTE as u64 + 1).read_to_end(&mut bytes);
    read.map_err(|e| internal(format!("{path}: {e}")))?;
    if bytes.len() > MOST_NOTE {
        return Err(invalid(format!("{path} is larger than {} KiB", MOST_NOTE >> 10)));
    }
    Ok((bytes, file))
}

/// Where a link of a note leads: `path` from the project folder, or with the `.md` that many links leave out.
fn find(path: &str) -> Option<String> {
    for path in [path.to_owned(), format!("{path}.md")] {
        let (dir, name) = holder(&path);
        if dir.is_ok_and(|dir| dir.info(name).is_ok()) {
            return Some(path);
        }
    }
    None
}

/// The folder in the project that holds the file of `path`, and its name.
fn holder(path: &str) -> (Result<Folder>, &str) {
    let (folder, name) = path.rsplit_once('/').map_or((None, path), |(folder, name)| (Some(folder), name));
    let mut folders = folder.into_iter().flat_map(|folder| folder.split('/')).peekable();
    // The notes folder can be a link that the user allowed, so it is opened by `notes`.
    let dir = if folders.peek() == Some(&FOLDER) {
        folders.next();
        notes().and_then(|dir| dir.ok_or_else(|| failed(path, ErrorKind::NotFound.into())))
    } else {
        project()
    };
    (dir.and_then(|dir| inside(dir, path, folders)), name)
}

/// The most matches that one search answers. The page shows that many and says so when there are more.
const MOST_HITS: usize = 200;
/// The most files that one search reads. Every search reads the notes again, so a larger project would make
/// each keystroke wait. The answer says so when there are more files.
const MOST_SEARCHED: usize = 5000;
/// The most characters of a line that one hit shows, see `context`.
const SHOWN_LINE: usize = 300;

/// The matches of `query` in the names and the text of the notes, the names first. A name is a hit with line 0,
/// and a line has its `ordinal` among the matches of its note, which the page counts the same way.
fn search(query: &str) -> Result<Value> {
    let needle: Vec<char> = fold(query).into_iter().map(|(_, c)| c).collect();
    if needle.is_empty() {
        return Ok(json!({ "hits": [], "more": false, "capped": false }));
    }
    let mut paths = list()?;
    let capped = paths.len() > MOST_SEARCHED;
    paths.truncate(MOST_SEARCHED);
    let (mut found, rest): (Vec<&String>, Vec<&String>) =
        paths.iter().partition(|path| !occurrences(path, &needle).is_empty());
    found.extend(rest);
    let mut hits = vec![];
    let mut more = false;
    'paths: for path in found {
        for hit in hits_in(path, &needle) {
            if hits.len() == MOST_HITS {
                more = true;
                break 'paths;
            }
            hits.push(hit);
        }
    }
    Ok(json!({ "hits": hits, "more": more, "capped": capped }))
}

/// The hits of one file: its name, and for a note each line that has the text. A hit has the marks of its
/// matches in the text, as character and length pairs.
fn hits_in(path: &str, needle: &[char]) -> Vec<Value> {
    let mut hits = vec![];
    let marks = occurrences(path, needle);
    if !marks.is_empty() {
        hits.push(json!({ "path": path, "line": 0, "text": path, "marks": marks, "ordinal": null }));
    }
    if is_note(path)
        && let Ok((text, _)) = read(path)
    {
        let mut ordinal = 0;
        for (number, line) in text.lines().enumerate() {
            let found = occurrences(line, needle);
            if found.is_empty() {
                continue;
            }
            let (shown, marks) = context(line, &found);
            hits.push(json!({ "path": path, "line": number + 1, "text": shown, "marks": marks, "ordinal": ordinal }));
            ordinal += found.len();
        }
    }
    hits
}

/// Where `needle` occurs in `text` without regard to case: the character and the length of each occurrence.
fn occurrences(text: &str, needle: &[char]) -> Vec<(usize, usize)> {
    let mut found = vec![];
    if needle.is_empty() {
        return found;
    }
    let folded = fold(text);
    let mut at = 0;
    while at + needle.len() <= folded.len() {
        if folded[at..at + needle.len()].iter().map(|&(_, c)| c).eq(needle.iter().copied()) {
            let start = folded[at].0;
            let end = folded[at + needle.len() - 1].0 + 1;
            found.push((start, end - start));
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

/// The characters of `text` in lower case, each with the index of the character that it comes from.
fn fold(text: &str) -> Vec<(usize, char)> {
    text.chars()
        .enumerate()
        .flat_map(|(index, c)| c.to_lowercase().map(move |lower| (index, lower)))
        .collect()
}

/// The text of a line around its matches: 40 characters before the first and 80 after the last one, and the
/// matches in that text. A line shows at most SHOWN_LINE characters from its first match on, so that one long
/// line cannot make a large answer.
fn context(line: &str, found: &[(usize, usize)]) -> (String, Vec<(usize, usize)>) {
    let chars: Vec<char> = line.chars().collect();
    let start = found[0].0.saturating_sub(40);
    let kept: Vec<(usize, usize)> = found
        .iter()
        .copied()
        .filter(|&(at, len)| at == found[0].0 || at + len <= start + SHOWN_LINE)
        .collect();
    let (at, len) = *kept.last().expect("the first match is kept");
    let end = (at + len + 80).min(chars.len());
    let shown = chars[start..end].iter().collect();
    (shown, kept.iter().map(|&(at, len)| (at - start, len)).collect())
}

/// The size of the file and its part from `offset`.
// The parts are not checked against a change of the file between them. Then the file shows broken until the
// user opens it again.
fn part(path: &str, offset: u64) -> Result<(u64, Vec<u8>)> {
    let (dir, name) = holder(path);
    if !is_shown(name) {
        return Err(invalid(format!("{path} does not end in one of .{}", SHOWN.join(", ."))));
    }
    let mut file = open(&dir?, name, path)?;
    let size = file.metadata().map_err(|e| internal(format!("{path}: {e}")))?.len();
    let mut bytes = vec![];
    let read = file.seek(SeekFrom::Start(offset)).and_then(|_| file.take(MOST_PIECE).read_to_end(&mut bytes));
    read.map_err(|e| internal(format!("{path}: {e}")))?;
    Ok((size, bytes))
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let n = three.iter().enumerate().fold(0, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            text.push(if i <= three.len() { DIGITS[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    text
}

/// Gives the new revision. `expected` is the revision that the caller has read. `None`: there must
/// be no such file.
fn save(path: &str, text: &str, expected: Option<&str>) -> Result<String> {
    let (folders, name) = parts(path, is_note)?;
    if text.len() > MOST_NOTE {
        return Err(invalid(format!("the text is larger than {} KiB", MOST_NOTE >> 10)));
    }
    let mut dir = match notes()? {
        Some(notes) => notes,
        None => {
            let project = project()?;
            if expected.is_none() {
                match project.make(FOLDER) {
                    Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(failed(path, e)),
                    _ => {}
                }
            }
            project.folder(FOLDER).map_err(|e| gone(failed(path, e)))?
        }
    };
    for part in folders {
        if expected.is_none() {
            match dir.make(part) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(failed(path, e)),
                _ => {}
            }
        }
        dir = dir.folder(part).map_err(|e| gone(failed(path, e)))?;
    }
    // One save at a time in this folder, so that of two windows with the same revision only one wins.
    let _lock = dir.lock().map_err(|e| failed(path, e))?;
    // Before any write, and again after the slow part.
    let old = expected.map(|expected| unchanged(&dir, name, path, expected)).transpose()?;
    // The rename would replace a file that the user protected.
    if old.is_some() && !dir.writable(name).map_err(|e| failed(path, e))? {
        return Err(invalid(format!("{path} is read-only")));
    }

    let unfinished = format!(".{}.unfinished", Uuid::new_v4());
    // A new note gets the permissions of a new file. Another one keeps those that it had.
    let mut file = dir.create(&unfinished, old.as_ref()).map_err(|e| failed(path, e))?;
    let written = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
    drop(file);
    let saved = written.map_err(|e| internal(format!("{path}: {e}"))).and_then(|()| {
        if let Some(expected) = expected {
            unchanged(&dir, name, path, expected)?;
        }
        dir.rename(&unfinished, name, expected.is_some()).map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => conflict(format!("{path} exists already")),
            // Windows refuses the name.
            _ => failed(path, e),
        })
    });
    if saved.is_err() {
        let _ = dir.remove(&unfinished);
    }
    saved?;
    Ok(revision(text.as_bytes()))
}

/// A new note next to `path`, with the first free name of `<name> copy.md`, `<name> copy 2.md`, ...
fn copy(path: &str, text: &str) -> Result<(String, String)> {
    let stem = &path[..path.len() - ".md".len()];
    let (folder, name) = stem.split_at(stem.rfind('/').map_or(0, |at| at + 1));
    let mut n = 0;
    loop {
        n += 1;
        let suffix = if n == 1 { " copy".into() } else { format!(" copy {n}") };
        let mut name = name.to_owned();
        while name.len() + suffix.len() + ".md".len() > LONGEST_NAME {
            name.pop();
        }
        let copy = format!("{folder}{name}{suffix}.md");
        match save(&copy, text, None) {
            Err(p) if p.code == "conflict" => {}
            saved => return Ok((copy, saved?)),
        }
    }
}

/// The caller has read the note, so a missing one is a change.
fn gone(p: Problem) -> Problem {
    match p.code {
        "not_found" => conflict(format!("{}, it was moved or deleted", p.message)),
        _ => p,
    }
}

/// Gives the file for its permissions.
fn unchanged(dir: &Folder, name: &str, path: &str, expected: &str) -> Result<File> {
    let (bytes, file) = content(dir, name, path).map_err(gone)?;
    if revision(&bytes) == expected {
        Ok(file)
    } else {
        Err(conflict(format!("{path} changed since it was read")))
    }
}
