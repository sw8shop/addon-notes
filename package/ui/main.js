// A change saves itself after a second without typing, when another note opens and when the user leaves
// the page. The client gives `reveal` only in the window, for a project on this computer. `browse` and
// `openIn` lead a link to what this page does not show.
function mount(root, { runAction, renderMarkdown, partUrl, reveal, picture, browse, openIn }) {
  root.innerHTML = `<style>${NOTES_STYLE}</style>
  <div class=notes>
    <nav aria-label=Notes>
      <div class=bar>${FOLD}<button type=button class=new>New note</button></div>
      <div class=search role=search><input type=text aria-label="Search notes" placeholder="Search notes"
          autocomplete=off autocapitalize=off autocorrect=off spellcheck=false><button type=button class=clear
          aria-label="Clear the search" hidden>×</button></div>
      <form class=naming hidden>
        <input aria-label="Name of the new note" placeholder="Name, or folder/name"
          autocomplete=off autocapitalize=off autocorrect=off spellcheck=false>
        <p class=hint role=status></p>
      </form>
      <p class=state role=status></p>
      <div class=rows></div>
    </nav>
    <article hidden>
      <header class=bar>
        ${FOLD}<span class=way hidden><button type=button class=back aria-label=Back>‹</button><button type=button
          class=forward aria-label=Forward>›</button></span><b class=name></b><span class=saving role=status></span>
        <div class=view role=group aria-label=View>
          <button type=button class=preview>Preview</button><button type=button class=edit>Edit</button>
        </div>
      </header>
      <div class=problem>
        <span role=status></span>
        <button type=button class=copy>Save a copy</button><button type=button class=reload>Reload</button>
      </div>
      <textarea class=text aria-label="Note in Markdown" autocomplete=off autocapitalize=off autocorrect=off
        spellcheck=false></textarea>
      <div class=page tabindex=0 aria-label=Note></div>
      <div class=media></div>
    </article>
    <div class=menu hidden><button type=button></button></div>
  </div>`;
  const get = (name) => root.querySelector(`.${name}`);
  const [rows, box, page, media, problem, naming, menu] =
    ["rows", "text", "page", "media", "problem", "naming", "menu"].map(get);
  const article = root.querySelector("article");
  const notes = root.querySelector(".notes");
  const folds = root.querySelectorAll(".fold");
  // A phone shows the list or the note, and a choice in the list shows the note.
  const phone = matchMedia("(max-width: 600px)");
  const field = naming.querySelector("input");
  const searchBox = root.querySelector(".search input");
  const clear = get("clear");

  let paths = null; // The notes on the disk, from the last list.
  let listed = ""; // Why there is no list.
  let link = null; // The notes folder when it is a link, from `root`: { state, target }.
  let notice = ""; // What happened to a note that is not open any more.
  let note = null; // The open note.
  let left = null; // The note before it, while its last save waits in line.
  let timer = 0;
  let shown = null; // The note in the text field.
  let drawn = null; // The note and text in the formatted view.
  let menuFor = null; // The row whose menu is open.
  let folded = false; // The list is hidden.
  const expanded = new Set(); // The open folders, each as "a/b/".
  const back = []; // Where the user was, each as `place` gives it.
  const forward = [];
  let goal = null; // The place to show in the open note: { part } or { at }.
  let lost = ""; // Why the last link led nowhere.
  let follows = 0;
  let query = ""; // The search, from two characters.
  let results = null; // The answer for `query`, SEARCHING while it runs, or null without a search.
  let chosen = ""; // The hit that was pressed, as its path and ordinal.
  const opened = new Set(); // The notes whose lines are all shown.
  let marked = null; // The block of the Preview that holds the match.
  let searches = 0; // Counts the searches, so that an answer to an older text is dropped.
  const SEARCHING = {};

  // The path from the project folder. A file outside notes/ has a / before that path.
  const full = (path) => path.startsWith("/") ? path.slice(1) : `notes/${path}`;
  const label = (path) => path.replace(/^\//, "");
  const nameOf = (path) => path.slice(path.lastIndexOf("/") + 1);
  // "a/" and "a/b/" of "a/b/c.md".
  const foldersOf = (path) => [...path.matchAll(/(?!^)\//g)].map(({ index }) => path.slice(0, index + 1));

  const create = (path, edit = false) => ({
    path, edit, ready: false, text: "", saved: "", revision: null,
    conflict: false, message: "", saving: false, queued: false, copy: false,
  });
  const adopt = (of, { text, revision }) =>
    Object.assign(of, { text, saved: text, revision, ready: true, conflict: false, message: "" });
  const dirty = (of) => !!of?.ready && of.text !== of.saved;
  // The program lists only notes and the files that the page shows.
  const isNote = (path) => path.endsWith(".md");
  // An HTML file is shown as its page, and only read.
  const isPage = (path) => /\.html?$/i.test(path);
  // A text field has only \n. A file with \r\n everywhere keeps it.
  const lines = (text) => text.replace(/\r\n?/g, "\n");

  // Each step starts after the answer of the one before, so a save sends the revision of the last save.
  let line = Promise.resolve();
  const queue = (work) => line = line.then(work).catch(() => {});

  // The program answers with a line of JSON, and `read` with the text after it.
  async function call(action, input) {
    const out = await runAction(action, input);
    const end = out.indexOf("\n");
    const head = JSON.parse(end < 0 ? out : out.slice(0, end));
    if (head.error) throw Object.assign(new Error(head.message), { code: head.error });
    return end < 0 ? head : { ...head, text: out.slice(end + 1) };
  }

  function list() {
    queue(async () => {
      try {
        paths = (await call("list")).paths;
        listed = "";
        link = null;
      } catch (error) {
        // A linked notes folder shows its own panel, not the message, see `linkPanel`.
        link = error.code === "link" ? await call("root").catch(() => null) : null;
        listed = link ? "" : error.message;
      }
      const first = paths?.find(isNote);
      if (!note && first) open(first);
      else render();
    });
  }

  // Never replaces a text that is not saved.
  function read(of) {
    queue(async () => {
      if (dirty(of) || of.conflict) return;
      try {
        const got = await call("read", of.path);
        if (!dirty(of)) adopt(of, got);
      } catch (error) {
        of.message = error.message;
      }
      render();
    });
  }

  function typeOf(path) {
    const end = path.slice(path.lastIndexOf(".") + 1).toLowerCase();
    return TYPES[end] ?? `image/${end}`;
  }

  // `path` is from the project folder. The client reads the file with `part`, as the element asks for it.
  function load(view, path) {
    const type = typeOf(path);
    view.src = partUrl("part", { path }, type);
    if (!type.startsWith("image/")) return;
    Object.assign(view, { tabIndex: 0, role: "button", ariaLabel: `Open large: ${nameOf(path)}` });
    view.onclick = () => large(path);
    view.onkeydown = (event) => {
      if (event.key !== "Enter" && event.key !== " ") return;
      event.preventDefault();
      view.click();
    };
  }

  function large(path) {
    picture({ url: partUrl("part", { path }, typeOf(path)), name: nameOf(path), path });
  }

  // An HTML file is untrusted. Its frame has no origin of its own and no script runs in it, and the page
  // makes no network load: each picture and stylesheet of the notes folder is read in, and nothing else.
  // Same as Files; see its page.
  function htmlBody(of) {
    const body = document.createElement("div");
    body.className = "html";
    const wait = document.createElement("p");
    wait.className = "loading";
    wait.textContent = "Loading…";
    body.append(wait);
    htmlPage(of).then(({ html, scripts }) => {
      if (drawn?.note !== of || drawn.text !== of.text) return;
      const frame = document.createElement("iframe");
      frame.title = of.path;
      frame.setAttribute("sandbox", "");
      frame.srcdoc = html;
      const line = document.createElement("p");
      line.className = "scripts";
      line.textContent = "This page has scripts. They do not run.";
      body.replaceChildren(...(scripts ? [line] : []), frame);
    });
    return body;
  }

  async function htmlPage(of) {
    const page = new DOMParser().parseFromString(of.text, "text/html");
    const folder = dirOf(of.path);
    const scripts = page.querySelector("script") !== null;
    for (const style of page.querySelectorAll("style")) style.textContent = cssOf(folder, style.textContent);
    for (const link of page.querySelectorAll('link[rel~="stylesheet" i]')) {
      const style = page.createElement("style");
      link.replaceWith(style);
      const at = inFolder(folder, link.getAttribute("href"));
      if (!at || !/\.css$/i.test(at)) continue;
      const sheet = await call("read", at).catch(() => null);
      style.textContent = cssOf(dirOf(at), sheet?.text ?? "");
    }
    for (const img of page.querySelectorAll("img[src]")) {
      const at = inFolder(folder, img.getAttribute("src"));
      const type = at && typeOf(at);
      if (type?.startsWith("image/")) img.setAttribute("src", partUrl("part", { path: full(at) }, type));
      else img.removeAttribute("src");
    }
    page
      .querySelectorAll("script, base, iframe, frame, frameset, object, embed, video, audio, source, track, picture, portal, meta[http-equiv]")
      .forEach((element) => element.remove());
    for (const element of page.querySelectorAll("*")) {
      for (const { name } of [...element.attributes]) {
        const attr = name.toLowerCase();
        if (attr.startsWith("on") || (LINK_ATTRS.has(attr) && !(attr === "src" && element.localName === "img"))) {
          element.removeAttribute(name);
        }
      }
      if (element.hasAttribute("style")) element.setAttribute("style", cssOf(folder, element.getAttribute("style")));
    }
    return { html: `<!doctype html>\n${page.documentElement.outerHTML}`, scripts };
  }

  // The attributes that name another file or a network address. None of them is followed.
  const LINK_ATTRS = new Set(["href", "xlink:href", "src", "srcset", "action", "formaction", "poster", "data", "background", "ping", "codebase", "lowsrc", "dynsrc"]);

  const dirOf = (path) => path.slice(0, path.lastIndexOf("/") + 1);

  // The path from the notes folder that a reference names from a file of `folder`. Null when it leaves the
  // notes folder, names a scheme or an absolute path, or is only a fragment.
  function inFolder(folder, ref) {
    if (!ref || /\\|^[a-z][a-z\d+.-]*:|^\//i.test(ref)) return null;
    let clean;
    try {
      clean = decodeURIComponent(ref.split(/[?#]/)[0]);
    } catch {
      return null;
    }
    const names = [];
    for (const part of (folder + clean).split("/")) {
      if (part === "" || part === ".") continue;
      if (part !== "..") names.push(part);
      else if (names.length) names.pop();
      else return null;
    }
    return names.length ? names.join("/") : null;
  }

  // A stylesheet keeps no @import, a network load. Each url() names a picture of the notes folder, or nothing.
  function cssOf(folder, css) {
    return css
      .replace(/@import\b[^;]*;?/gi, "")
      .replace(/url\(\s*(["']?)([^"')]*)\1\s*\)/gi, (_, _quote, ref) => {
        const at = inFolder(folder, ref);
        const type = at && typeOf(at);
        return type?.startsWith("image/") ? `url("${partUrl("part", { path: full(at) }, type)}")` : "none";
      });
  }

  // A picture inside a note, by its path or by the [[name]]. The program reads only the project, so no
  // absolute path.
  function image(path, name, wiki) {
    if (wiki) path = named(wiki) && full(named(wiki));
    if (!path || /^(\/|[a-z]:)/i.test(path) || !typeOf(path).startsWith("image/")) return null;
    const view = document.createElement("img");
    view.alt = name;
    // It moves the text below it.
    view.addEventListener("load", () => requestAnimationFrame(() => reach()));
    load(view, path);
    return view;
  }

  function look(of) {
    const type = typeOf(of.path);
    const kind = type === "application/pdf" ? "PDF" : type.slice(0, type.indexOf("/"));
    const view = document.createElement({ image: "img", video: "video", audio: "audio", PDF: "iframe" }[kind]);
    if (kind === "image") view.alt = of.path;
    if (kind === "video") view.setAttribute("playsinline", "");
    const plays = kind === "video" || kind === "audio";
    if (plays) Object.assign(view, { controls: true, preload: "metadata" });
    view.addEventListener(plays ? "loadedmetadata" : "load", () => {
      of.ready = true;
      renderNote();
    });
    view.onerror = () => {
      of.message = `No preview: the window cannot ${kind === "audio" ? "play this audio file" : `show this ${kind}`}.`;
      renderNote();
    };
    load(view, full(of.path));
    of.view = view;
  }

  // In line, so that it sends the newest text with the newest revision. With `copy` a conflict saves
  // the text as a new note next to it.
  function save(of = note, copy = false) {
    clearTimeout(timer);
    if (!of) return;
    of.copy ||= copy;
    if (of.queued) return;
    of.queued = true;
    queue(async () => {
      of.queued = false;
      if (!dirty(of) || (of.conflict && !of.copy)) return;
      const text = of.text;
      of.saving = true;
      renderNote();
      try {
        const got = await call("save", { path: of.path, text, revision: of.revision, copy: of.copy });
        if (got.path === of.path) Object.assign(of, { saved: text, revision: got.revision, conflict: false, message: "" });
        else copied(of, got, text);
      } catch (error) {
        if (error.code === "conflict") of.conflict = true;
        of.message = `Not saved. ${error.message}`;
      }
      Object.assign(of, { saving: false, copy: false });
      if (left === of && !dirty(of)) left = null;
      render();
    });
  }

  // The note changed on the disk, and `text` is in a new note at `got.path` now.
  function copied(of, got, text) {
    if (left === of) left = null;
    if (of === note) {
      // What the user typed meanwhile goes on in the copy.
      note = adopt(create(got.path, of.edit), { text, revision: got.revision });
      note.text = of.text;
      note.message = `Your text is in this copy. ${of.path} has the text from the disk.`;
      if (dirty(note)) save(note);
    } else {
      notice = `${of.path} changed on the disk, so your text is in ${got.path}.`;
    }
    list();
  }

  function switchTo(next) {
    unmark();
    if (dirty(note)) {
      left = note;
      save(note, true);
    }
    notice = lost = "";
    goal = null;
    note = next;
    if (!next.path.startsWith("/")) foldersOf(next.path).forEach((folder) => expanded.add(folder));
  }

  // A click on the open file shows it again from the disk.
  function open(path) {
    if (note?.path === path && isNote(path)) return;
    if (note?.path !== path) remember();
    show(path);
  }

  function show(path, edit = false) {
    switchTo(create(path, edit));
    (isNote(path) || isPage(path) ? read : look)(note);
    render();
  }

  const place = () => ({ path: note.path, edit: note.edit, at: (note.edit ? box : page).scrollTop });
  function remember() {
    if (!note) return;
    back.push(place());
    forward.length = 0;
  }

  function step(from, to) {
    const next = from.pop();
    if (!next) return;
    follows++;
    to.push(place());
    if (next.path === note.path) note.edit = next.edit;
    else show(next.path, next.edit);
    lost = "";
    goal = next;
    render();
  }

  // Shows the place in the open note, and again after each picture above it, until the user moves.
  function reach(first = false) {
    if (!goal || !note?.ready) return;
    if (goal.find !== undefined) {
      const block = findBlock(goal.find, goal.ordinal);
      if (!block) return;
      third(block);
      if (first) {
        unmark();
        marked = block;
        block.classList.add("found");
      }
      return;
    }
    if (goal.at !== undefined) (note.edit ? box : page).scrollTop = goal.at;
    else {
      const heading = renderMarkdown.heading(page, goal.part);
      if (!heading) [goal, lost] = [null, `No heading "${goal.part}" in ${note.path}`];
      else if (first) renderMarkdown.mark(heading);
      else heading.scrollIntoView();
    }
  }
  for (const kind of ["wheel", "pointerdown", "keydown", "touchstart"]) {
    article.addEventListener(kind, () => goal = null, { capture: true, passive: true });
  }

  // The disk can write ü as two characters, and a link can have other capitals.
  const plain = (path) => path.normalize("NFC").toLowerCase();
  const pick = (fits) => paths?.find((path) => fits(plain(path)));
  // As it is written, or without its .md.
  const inList = (path) => pick((p) => p === plain(path)) ?? pick((p) => p === `${plain(path)}.md`);
  // Anywhere in the notes, nearest to the top first.
  function named(name) {
    const end = plain(name.replace(/^\/+/, ""));
    const all = (paths ?? []).filter((path) => [end, `${end}.md`].some((e) => `/${plain(path)}`.endsWith(`/${e}`)));
    return all.sort((a, b) => a.split("/").length - b.split("/").length)[0];
  }

  // `target` is of renderMarkdown.
  async function follow(target) {
    const mine = ++follows;
    lost = "";
    renderNote();
    if (target.url) return browse(target.url);
    const say = (text) => {
      if (mine !== follows) return;
      lost = text;
      renderNote();
    };
    if (target.bad) return say(`This link does not open here: ${target.bad}`);
    const { name, path, part } = target;
    if (!name && !path) return visit(note.path, part);

    const inNotes = path?.startsWith("notes/") ? path.slice("notes/".length) : null;
    const find = () => name ? named(name) : inNotes && inList(inNotes);
    let found = find();
    if (!found) {
      // An agent can have written it since the last list.
      await queue(async () => paths = (await call("list")).paths);
      found = find();
      if (mine !== follows) return;
    }
    if (found) return visit(found, part);
    const nothing = `Nothing found at ${name ?? inNotes ?? path}`;
    if (name) return say(nothing);
    if (inNotes && pick((p) => p.startsWith(`${plain(inNotes)}/`))) {
      foldersOf(`${inNotes}/`).forEach((folder) => expanded.add(folder));
      folded = false;
      return render();
    }
    let there;
    try {
      there = await call("find", path);
    } catch {
      return say(nothing);
    }
    if (mine !== follows) return;
    if (!there.path) return say(nothing);
    if (there.shown) return visit(`/${there.path}`, "");
    // It stays open behind the other page, and its text must not wait there.
    save(note);
    if (!await openIn("files", there.path)) say(`${there.path} does not show here, and this project does not have Files.`);
  }

  function visit(path, part) {
    if (typeOf(full(path)).startsWith("image/") && !isNote(path)) return large(full(path));
    remember();
    if (path !== note.path) show(path);
    note.edit = false;
    folded ||= phone.matches;
    // A link to the open note itself leads to its top.
    goal = part && isNote(path) ? { part } : { at: 0 };
    render();
  }

  // Each change of the text runs a search, and an answer to an older text is dropped.
  function runSearch(text) {
    const typed = text.trim();
    query = typed.length >= 2 ? typed : "";
    clear.hidden = !text;
    chosen = "";
    opened.clear();
    searches++;
    const mine = searches;
    if (!query) {
      results = null;
      unmark();
      return render();
    }
    results = SEARCHING;
    render();
    call("search", query).then(
      (answer) => {
        if (mine !== searches) return;
        results = { ...answer, query };
        render();
      },
      (error) => {
        if (mine !== searches) return;
        results = { error: error.message, query };
        render();
      },
    );
  }

  function unmark() {
    marked?.classList.remove("found");
    marked = null;
  }

  // The results stand in place of the list. Each note has one block: its name, then up to three lines.
  function resultRows() {
    const status = (text) => Object.assign(document.createElement("p"), { textContent: text });
    if (results === SEARCHING) return [status("Searching…")];
    if (results.error) return [status(results.error)];
    const out = [];
    if (results.more) out.push(status("Only the first 200 matches. Type more."));
    if (results.capped) out.push(status("Only the first 5000 files were searched."));
    if (!results.hits.length) out.push(status(`No note matches “${results.query}”.`));
    const groups = new Map();
    for (const hit of results.hits) {
      if (!groups.has(hit.path)) groups.set(hit.path, []);
      groups.get(hit.path).push(hit);
    }
    for (const [path, hits] of groups) out.push(resultBlock(path, hits));
    return out;
  }

  function resultBlock(path, hits) {
    const block = document.createElement("div");
    block.className = "group";
    const name = hits.find((hit) => hit.line === 0);
    const lines = hits.filter((hit) => hit.line > 0);
    const head = Object.assign(document.createElement("button"), { type: "button", className: "head", title: path });
    // The folder is muted, and the name of the note, without its .md, is the title.
    const chars = Array.from(isNote(path) ? path.slice(0, -3) : path);
    const cut = chars.lastIndexOf("/") + 1;
    const marks = name ? name.marks : [];
    const folder = Object.assign(document.createElement("span"), { className: "folder" });
    folder.append(...highlight(chars.slice(0, cut).join(""), marks.filter(([at]) => at < cut)));
    const title = Object.assign(document.createElement("span"), { className: "title" });
    title.append(...highlight(chars.slice(cut).join(""), marks.filter(([at]) => at >= cut).map(([at, len]) => [at - cut, len])));
    head.append(folder, title);
    head.onclick = () => openHit(path, null);
    const shown = opened.has(path) ? lines : lines.slice(0, 3);
    block.append(head, ...shown.map(snippet));
    if (shown.length < lines.length) {
      const more = Object.assign(document.createElement("button"), {
        type: "button", className: "more", textContent: `and ${lines.length - shown.length} more`,
      });
      more.onclick = () => {
        opened.add(path);
        render();
      };
      block.append(more);
    }
    return block;
  }

  // The text with its matches, each a [character, length] pair, on the tab ground.
  function highlight(text, marks) {
    const chars = Array.from(text);
    const out = [];
    let from = 0;
    for (const [at, len] of marks) {
      out.push(chars.slice(from, at).join(""));
      out.push(Object.assign(document.createElement("span"), { className: "hit", textContent: chars.slice(at, at + len).join("") }));
      from = at + len;
    }
    out.push(chars.slice(from).join(""));
    return out;
  }

  function snippet(hit) {
    const key = `${hit.path}\n${hit.ordinal}`;
    const button = Object.assign(document.createElement("button"), {
      type: "button", className: chosen === key ? "snippet chosen" : "snippet",
    });
    button.append(...highlight(hit.text, hit.marks));
    button.onclick = () => {
      chosen = key;
      openHit(hit.path, hit.ordinal);
    };
    return button;
  }

  // A press on a line opens the note in Preview at its match. A press on a name opens it from the top.
  function openHit(path, ordinal) {
    visit(path, "");
    if (ordinal === null) return;
    goal = { find: results.query, ordinal };
    render();
  }

  // The block of the Preview that holds the `ordinal`th match of `text`, counted as the search counts it.
  function findBlock(text, ordinal) {
    const needle = text.toLowerCase();
    let seen = 0;
    for (const block of page.children) {
      const count = block.textContent.toLowerCase().split(needle).length - 1;
      if (ordinal < seen + count) return block;
      seen += count;
    }
    return null;
  }

  // A hit lands a third from the top of the page, so that there is room below it.
  function third(block) {
    const top = block.getBoundingClientRect().top - page.getBoundingClientRect().top;
    page.scrollTop += top - page.clientHeight / 3;
  }

  // A notes folder that is a link shows the link, and the user allows it with the button. Until then the list
  // has no New note and no search. See design/notes.md.
  function linkPanel() {
    const { state, target } = link;
    const panel = document.createElement("div");
    panel.className = "linked";
    const first = document.createElement("p");
    const text = document.createElement("p");
    const path = document.createElement("p");
    path.className = "target";
    path.textContent = target;
    if (state === "refused") {
      first.textContent = "The notes folder links to";
      text.textContent = "It is or holds the sw8shop home. Notes does not open it.";
      panel.append(first, path, text);
      return panel;
    }
    first.textContent = state === "changed" ? "The notes folder now links to" : "The notes folder is a link to";
    text.textContent = "Notes are read and changed there.";
    const refusal = document.createElement("p");
    refusal.className = "refusal";
    refusal.setAttribute("role", "status");
    const use = document.createElement("button");
    use.type = "button";
    use.className = "allow";
    use.textContent = "Use this folder";
    use.onclick = () => allowLink(target, refusal);
    panel.append(first, path, text, use, refusal);
    return panel;
  }

  async function allowLink(target, refusal) {
    try {
      await call("allow", { target });
      link = null;
      list();
    } catch (error) {
      refusal.textContent = error.message;
    }
  }

  function render() {
    const state = get("state");
    state.textContent = link ? "" : notice || listed || (paths === null ? "Loading…" : paths.length || note ? "" : "No notes yet.");
    state.hidden = !state.textContent;
    const tree = new Map(); // A folder is a Map of its folders and files, and a file is null.
    for (const path of new Set([...(paths ?? []), ...(note?.ready && !note.path.startsWith("/") ? [note.path] : [])])) {
      let level = tree;
      for (const folder of foldersOf(path)) {
        if (!level.has(folder)) level.set(folder, new Map());
        level = level.get(folder);
      }
      level.set(path, null);
    }
    notes.classList.toggle("folded", folded);
    for (const fold of folds) {
      fold.title = folded ? "Show the notes" : "Hide the notes";
      fold.setAttribute("aria-label", fold.title);
    }
    folds[0].hidden = !note;
    const focused = rows.contains(document.activeElement) ? document.activeElement.title : null;
    root.querySelector(".new").hidden = !!link;
    root.querySelector(".search").hidden = !!link;
    if (link) naming.hidden = true;
    rows.replaceChildren(...(link ? [linkPanel()] : query ? resultRows() : draw(tree, 0)));
    if (focused) [...rows.children].find((r) => r.title === focused)?.focus();
    renderNote();
  }

  // Folders come before files, and an open folder's rows follow it.
  function draw(level, depth) {
    const keys = [...level.keys()].sort();
    return [...keys.filter((key) => level.get(key)), ...keys.filter((key) => !level.get(key))].flatMap((key) => {
      const button = row(key, depth, !!level.get(key));
      return expanded.has(key) ? [button, ...draw(level.get(key), depth + 1)] : [button];
    });
  }

  function row(path, depth, folder) {
    const button = document.createElement("button");
    button.type = "button";
    button.title = path;
    button.style.paddingLeft = `${8 + depth * 16}px`;
    const name = path.slice(path.lastIndexOf("/", path.length - 2) + 1, folder ? -1 : isNote(path) ? -3 : undefined);
    for (const [kind, text] of [["twisty", folder ? "›" : ""], ["file", name]]) {
      const part = document.createElement("span");
      part.className = kind;
      part.textContent = text;
      button.append(part);
    }
    if (folder) {
      button.setAttribute("aria-expanded", expanded.has(path));
      button.onclick = () => {
        if (!expanded.delete(path)) expanded.add(path);
        render();
      };
    } else {
      if (path === note?.path) button.setAttribute("aria-current", "true");
      button.onclick = () => {
        folded ||= phone.matches;
        open(path);
      };
    }
    if (path === menuFor) button.dataset.menu = "";
    return button;
  }

  function renderNote() {
    article.hidden = !note;
    if (!note) return;
    get("name").textContent = get("name").title = label(note.path);
    // Both stay once they are there, so that nothing jumps.
    if (back.length) get("way").hidden = false;
    for (const [button, places] of [[get("back"), back], [get("forward"), forward]]) {
      button.disabled = !places.length;
      button.title = places.length ? label(places.at(-1).path) : "";
    }
    get("saving").textContent = note.saving ? "Saving…" : "";
    const html = isPage(note.path);
    const file = !isNote(note.path) && !html;
    get("view").hidden = !note.ready || file;
    get("edit").textContent = html ? "Source" : "Edit";
    get("edit").setAttribute("aria-pressed", note.edit);
    get("preview").setAttribute("aria-pressed", !note.edit);

    const text = note.conflict
      ? "This note changed on the disk after it was read. Your text is not saved."
      : note.message || lost || (note.ready ? "" : "Loading…");
    problem.firstElementChild.textContent = text;
    problem.classList.toggle("lost", !!lost && text === lost);
    problem.hidden = !text;
    get("copy").hidden = get("reload").hidden = !note.conflict;
    get("copy").disabled = get("reload").disabled = note.saving;

    box.readOnly = html;
    box.hidden = !note.ready || !note.edit || file;
    page.hidden = !note.ready || note.edit || file;
    page.classList.toggle("html", html);
    // A video that leaves the page stops.
    if (media.firstChild !== (note.view ?? null)) media.replaceChildren(...(note.view ? [note.view] : []));
    media.hidden = !note.view;
    if (note.view) note.view.hidden = !note.ready || !!note.message;
    // Only a text from elsewhere goes into the field, never the one that the user types.
    if (shown !== note || box.value !== lines(note.text)) {
      const at = shown === note ? box.selectionStart : 0;
      box.value = note.text;
      box.setSelectionRange(at, at);
      if (shown !== note) box.scrollTop = 0;
      shown = note;
    }
    if (!page.hidden && (drawn?.note !== note || drawn.text !== note.text)) {
      page.replaceChildren(html ? htmlBody(note) : renderMarkdown(note.text, { path: full(note.path), image, link: follow }));
      if (drawn?.note !== note) page.scrollTop = 0;
      drawn = { note, text: note.text };
    }
    if (goal && !goal.reached && note.ready) {
      goal.reached = true;
      reach(true);
      if (lost) renderNote();
    }
  }

  box.oninput = () => {
    const of = note;
    const windows = /\r\n/.test(of.saved) && !/(^|[^\r])\n/.test(of.saved);
    of.text = windows ? box.value.replace(/\n/g, "\r\n") : box.value;
    if (!of.conflict) of.message = "";
    lost = "";
    clearTimeout(timer);
    timer = setTimeout(() => save(of), 1000);
    renderNote();
  };
  box.onclick = (event) => {
    if (!event.metaKey && !event.ctrlKey) return;
    const target = renderMarkdown.linkAt(box.value, box.selectionStart, full(note.path));
    if (target) follow(target);
  };
  get("back").onclick = () => step(back, forward);
  get("forward").onclick = () => step(forward, back);
  const view = (edit) => () => {
    note.edit = edit;
    lost = "";
    renderNote();
    (edit ? box : page).focus();
  };
  get("edit").onclick = view(true);
  get("preview").onclick = view(false);

  function showMenu(path, x, y) {
    menuFor = path;
    menu.hidden = path === null;
    if (path !== null) {
      const { width, height } = menu.getBoundingClientRect();
      menu.style.left = `${x + width > innerWidth ? x - width : x}px`;
      menu.style.top = `${y + height > innerHeight ? y - height : y}px`;
    }
    render();
  }
  rows.oncontextmenu = (event) => {
    const row = event.target.closest("button");
    if (!reveal || !row) return;
    event.preventDefault();
    showMenu(row.title, event.clientX, event.clientY);
  };
  menu.firstElementChild.textContent = reveal?.title ?? "";
  menu.firstElementChild.onclick = () => {
    reveal(`notes/${menuFor}`);
    showMenu(null);
  };
  const away = (event) => {
    if (menuFor !== null && !menu.contains(event.target)) showMenu(null);
  };
  document.addEventListener("pointerdown", away);
  document.addEventListener("scroll", away, true);

  for (const fold of folds) {
    fold.onclick = () => {
      folded = !folded;
      render();
    };
  }

  get("copy").onclick = () => save(note, true);
  get("reload").onclick = () => {
    const of = note;
    queue(async () => {
      try {
        adopt(of, await call("read", of.path));
      } catch (error) {
        of.message = error.code === "not_found" ? "The note is gone. Save a copy keeps your text." : error.message;
      }
      render();
    });
  };

  searchBox.oninput = () => runSearch(searchBox.value);
  searchBox.onkeydown = (event) => {
    if (event.key !== "Escape") return;
    searchBox.value = "";
    runSearch("");
  };
  clear.onclick = () => {
    searchBox.value = "";
    runSearch("");
    searchBox.focus();
  };

  get("new").onclick = () => {
    naming.hidden = false;
    field.focus();
  };
  naming.onkeydown = (event) => {
    if (event.key !== "Escape") return;
    naming.hidden = true;
    get("hint").textContent = "";
  };
  naming.onsubmit = (event) => {
    event.preventDefault();
    const name = field.value.trim();
    if (!name) return;
    const path = name.endsWith(".md") ? name : `${name}.md`;
    queue(async () => {
      try {
        const got = await call("save", { path, text: "", revision: null });
        naming.hidden = true;
        field.value = get("hint").textContent = "";
        remember();
        switchTo(adopt(create(got.path, true), { text: "", revision: got.revision }));
        folded ||= phone.matches;
        list();
        render();
        box.focus();
      } catch (error) {
        get("hint").textContent = error.code === "conflict" ? `${path} exists already.` : error.message;
      }
    });
  };

  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && menuFor !== null) return showMenu(null);
    if ((event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey && event.key === "f") {
      event.preventDefault();
      searchBox.focus();
      return;
    }
    const command = (event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey;
    const alt = event.altKey && !event.metaKey && !event.ctrlKey && !/^(TEXTAREA|INPUT)$/.test(event.target.tagName);
    // By the place of the key: a Turkish keyboard has other letters there.
    const way = command && { BracketLeft: -1, BracketRight: 1 }[event.code] || alt && { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (way) {
      event.preventDefault();
      return way < 0 ? step(back, forward) : step(forward, back);
    }
    if (!command || event.key !== "s") return;
    event.preventDefault();
    save(note);
  });
  // Agents write notes too.
  window.addEventListener("focus", () => {
    list();
    if (note?.ready && !note.saving && isNote(note.path)) read(note);
  });
  list();
  render();

  return {
    // The client runs this save after the page is gone, so a conflict keeps the text as a copy.
    leave() {
      const of = [note, left].find(dirty);
      return of ? { action: "save", input: { path: of.path, text: of.text, revision: of.revision, copy: true } } : null;
    },
  };
}

// A sidebar, for the button that shows and hides the list.
const FOLD = `<button type=button class=fold><svg width=18 height=18 viewBox="0 0 18 18" fill=none stroke=currentColor
  stroke-width=1.6 aria-hidden=true><rect x=2 y=3 width=14 height=12 rx=2.5 /><path d="M7 3v12" /></svg></button>`;

// The types of the files that the page shows. Any other is image/ and the end of its name.
const TYPES = {
  __proto__: null, // A name can end in .constructor.
  jpg: "image/jpeg", svg: "image/svg+xml", ico: "image/x-icon", tif: "image/tiff",
  mp4: "video/mp4", m4v: "video/mp4", mov: "video/quicktime", webm: "video/webm", pdf: "application/pdf",
  mp3: "audio/mpeg", m4a: "audio/mp4", aac: "audio/aac", wav: "audio/wav", flac: "audio/flac", ogg: "audio/ogg",
  oga: "audio/ogg", opus: "audio/ogg", weba: "audio/webm", aif: "audio/aiff", aiff: "audio/aiff", caf: "audio/x-caf",
};

const NOTES_STYLE = `
  .notes {
    display: grid; grid-template-columns: minmax(180px, 28%) minmax(0, 1fr); height: 100vh;
    font: 13px/1.4 var(--ui);
  }
  .notes, .notes * { box-sizing: border-box; }
  .notes [hidden] { display: none !important; }
  .notes button {
    margin: 0; border: 0; padding: 0 10px; border-radius: 6px; background: none; color: inherit; font: inherit;
    white-space: nowrap; cursor: default;
  }
  .notes :focus-visible { outline: 2px solid var(--here); outline-offset: 2px; }
  .notes button:disabled { color: var(--muted); }

  nav { min-height: 0; overflow: auto; padding: 14px 8px; border-right: 1px solid var(--line); }
  nav p { margin: 0; padding: 4px 8px; color: var(--muted); overflow-wrap: anywhere; }
  .notes :is(.new, .problem button) { flex: none; min-height: 30px; padding: 0 12px; border: 1px solid var(--edge); border-radius: 8px; font-weight: 600; }
  .notes :is(.new, .problem button):hover { background: var(--tab); }
  .notes .new { display: block; width: 100%; margin-bottom: 10px; text-align: center; }
  .naming { margin: 0 0 10px; }
  .naming input { width: 100%; min-height: 30px; padding: 0 8px; border: 1px solid var(--edge); border-radius: 8px; background: var(--field); color: inherit; font: inherit; }
  .notes .rows button { display: flex; align-items: center; gap: 4px; width: 100%; min-height: 28px; padding: 2px 8px; text-align: left; }
  .notes .rows button:hover { background: var(--field); }
  .notes .rows [aria-current] { background: var(--tab); }
  .rows button:focus-visible { outline-offset: -2px; }
  .file { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: pre; }
  .twisty { flex: none; width: 12px; text-align: center; color: var(--muted); }
  [aria-expanded=true] > .twisty { transform: rotate(90deg); }

  article { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  header { flex: none; display: flex; align-items: center; gap: 10px; height: 48px; padding: 0 12px 0 10px; }
  .notes.folded { grid-template-columns: minmax(0, 1fr); }
  .notes.folded nav, .notes nav .fold { display: none; }
  .notes .fold { flex: none; display: grid; place-items: center; width: 32px; height: 32px; padding: 0; border-radius: var(--r-control); color: var(--here); }
  .notes.folded .fold { color: var(--muted); }
  .notes .fold:hover { background: var(--hover); }
  .way { flex: none; display: flex; }
  .notes .way button { width: 32px; height: 32px; padding: 0; border-radius: var(--r-control); font-size: 20px; line-height: 1; }
  .notes .way button:hover { background: var(--hover); }
  .notes .way button:disabled { background: none; color: inherit; opacity: .4; }
  .name { flex: 0 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; }
  .saving { flex: 1; color: var(--muted); font-size: 12px; }
  .view { flex: none; display: flex; padding: 2px; border-radius: 8px; background: var(--field); }
  .notes .view button { min-height: 26px; color: var(--muted); font-weight: 600; }
  .notes .view [aria-pressed=true] { background: var(--tab); color: var(--here); }
  .problem { flex: none; display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 0 12px 8px 22px; color: var(--muted); }
  .problem span { flex: 1 1 200px; overflow-wrap: anywhere; }
  .problem:is(.lost, :has(button:not([hidden]))) span { color: var(--state-blocked); }

  .text {
    flex: 1; min-height: 0; width: 100%; margin: 0; border: 0; padding: 8px 22px 22px; resize: none;
    background: none; color: inherit; caret-color: var(--here); font: 12.5px/1.6 var(--mono); user-select: text;
  }
  .notes .text:focus { outline: none; }

  .media { flex: 1; display: flex; align-items: flex-start; min-height: 0; padding: 8px 22px 22px; }
  .media:has(iframe) { padding: 0; }
  .media :is(img, video) { max-width: 100%; max-height: 100%; }
  .notes [role=button] { cursor: zoom-in; }
  .media video { border-radius: var(--r-small); }
  .media audio { width: min(100%, 480px); }
  .media iframe { width: 100%; height: 100%; border: 0; }

  .menu { position: fixed; z-index: 1; min-width: 180px; padding: 6px; border: 1px solid var(--edge); border-radius: var(--r-tile); background: var(--field); color: var(--text); }
  .notes .menu button { display: block; width: 100%; min-height: 32px; padding: 5px 10px; border-radius: var(--r-control); text-align: left; }
  .notes .menu button:hover { background: var(--hover); }
  .notes .rows [data-menu] { outline: 2px solid var(--edge); outline-offset: -2px; }

  .page { flex: 1; min-height: 0; overflow: auto; padding: 8px 22px 22px; font-size: 14px; line-height: 1.6; overflow-wrap: anywhere; cursor: auto; user-select: text; }
  .notes .page:focus-visible { outline-offset: -2px; }
  .page > * { max-width: 680px; }
  .page :is(h1, h2, h3, h4, h5, h6) { margin: 22px 0 0; font-size: 14px; font-weight: 700; line-height: 1.35; }
  .page h1 { font-size: 21px; font-weight: 720; }
  .page h2 { font-size: 18px; }
  .page h3 { font-size: 16px; }
  .page :is(p, ul, ol, pre, blockquote, div) { margin: 10px 0 0; }
  .page > :first-child, .page :is(li, blockquote, .task div) > :first-child { margin-top: 0; }
  .page :is(ul, ol) { padding-left: 24px; }
  .page li { margin: 3px 0; }
  .page li :is(ul, ol) { margin-top: 3px; }
  .page .task { display: flex; align-items: baseline; gap: 8px; margin-left: -20px; }
  .page .task > div { min-width: 0; margin: 0; }
  .page input { flex: none; margin: 0; accent-color: var(--here); opacity: 1; }
  .page code { padding: 1px 5px; border-radius: 4px; background: var(--tab); font: .9em var(--mono); user-select: text; }
  .page pre { padding: 10px 14px; overflow: auto; border-radius: 8px; background: var(--field); }
  .page pre code { padding: 0; background: none; font: 12.5px/1.6 var(--mono); overflow-wrap: normal; }
  .page img { max-width: 100%; max-height: 60vh; border-radius: var(--r-small); }
  .page blockquote { padding-left: 14px; border-left: 2px solid var(--edge); color: var(--muted); }
  .page hr { margin: 22px 0; border: 0; border-top: 1px solid var(--line); }
  .page .table { overflow-x: auto; }
  .page table { border-collapse: collapse; }
  .page :is(th, td) { padding: 6px 16px 6px 0; border-bottom: 1px solid var(--line); text-align: left; vertical-align: top; overflow-wrap: normal; }
  .page th { color: var(--muted); font-weight: 600; }
  .link { text-decoration: underline var(--edge); text-underline-offset: 3px; cursor: pointer; }
  .link.web::after { content: "↗"; display: inline-block; margin-left: 2px; color: var(--muted); }
  .image { color: var(--muted); font-style: italic; }

  .notes .page.html { padding: 0; background: #fff; overflow: hidden; }
  .notes .page.html .html { display: flex; flex-direction: column; height: 100%; }
  .notes .page.html iframe { flex: 1; width: 100%; border: 0; }
  .notes .page.html .scripts, .notes .page.html .loading { margin: 0; padding: 6px 16px; border-bottom: 1px solid var(--line); color: var(--muted); font-size: var(--size-small); }
  .notes .linked { padding: 12px 16px 0; }
  .notes .linked p { margin: 0 0 12px; }
  .notes .linked .target { font-family: var(--mono); font-size: var(--size-small); overflow-wrap: anywhere; user-select: text; }
  .notes .linked .allow { min-height: 30px; padding: 0 12px; border: 1px solid var(--edge); border-radius: var(--r-control); background: transparent; color: inherit; font: inherit; }
  .notes .linked .refusal { color: var(--state-blocked); }
  .search { position: relative; margin: 0 0 10px; }
  .search input { display: block; width: 100%; min-height: 30px; padding: 0 30px 0 8px; border: 1px solid var(--edge); border-radius: var(--r-control); background: var(--field); color: inherit; font: inherit; }
  .notes .search .clear { position: absolute; top: 50%; right: 4px; transform: translateY(-50%); width: 22px; height: 22px; min-height: 22px; padding: 0; border-radius: var(--r-small); }
  .notes .rows .group { margin: 0 0 12px; }
  .notes .rows .head, .notes .rows .snippet, .notes .rows .more { display: block; width: 100%; min-height: 0; padding: 4px 8px; text-align: left; }
  .notes .rows .head { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .notes .rows .head .folder { color: var(--muted); }
  .notes .rows .head .title { font-weight: 650; }
  .notes .rows .snippet { white-space: normal; overflow-wrap: anywhere; font-size: var(--size-small); }
  .notes .rows .snippet.chosen { background: var(--tab); }
  .notes .rows .more { color: var(--muted); }
  .hit { border-radius: 3px; background: var(--tab); font-weight: 650; }
  .page .found { border-radius: 6px; background: var(--tab); }

  @media (max-width: 600px) {
    .notes { grid-template-columns: minmax(0, 1fr); }
    .notes:not(.folded) article { display: none; }
    nav { display: flex; flex-direction: column; padding: 0; border-right: 0; }
    .rows { flex: 1; min-height: 0; overflow: auto; padding: 8px; }
    .naming { order: 1; margin: 8px; }
    .bar { order: 2; flex: none; display: flex; align-items: center; gap: 10px; height: 48px; padding: 0 8px; border-top: 1px solid var(--line); }
    .notes nav .fold { display: grid; }
    .notes :is(.fold, .way button) { width: 44px; height: 44px; }
    .notes .new { width: auto; margin: 0 0 0 auto; }
    .notes .rows button { min-height: 40px; }
    .search { margin: 8px; }
    .notes .search input { min-height: 44px; }
    .notes .search .clear { right: 0; width: 44px; height: 44px; min-height: 44px; }
    .notes .linked .allow { min-height: 44px; }
    .text, .page, .media { padding-right: 16px; padding-left: 16px; }
  }
`;
