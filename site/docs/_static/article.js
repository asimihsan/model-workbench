// Read only the static companion associated with this article. Never serialize the DOM.
export async function readArticle(link) {
  const url = new URL(link.href);
  if (url.origin !== location.origin || url.href !== new URL("index.md", location.href).href) {
    throw Error("Unexpected Markdown URL");
  }
  const response = await fetch(url, {redirect:"error", credentials:"omit"});
  if (!response.ok || response.headers.get("content-type")?.split(";")[0] !== "text/markdown") {
    throw Error("Markdown unavailable");
  }
  const bytes = await response.arrayBuffer();
  if (bytes.byteLength > 1024 * 1024) throw Error("Oversized article");
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  const hex = Array.from(new Uint8Array(digest), b => b.toString(16).padStart(2, "0")).join("");
  if (hex !== link.dataset.sha256) throw Error("Markdown differs from this page");
  return new TextDecoder("utf-8", {fatal:true}).decode(bytes);
}

const bar = document.querySelector(".page-copy");
const lesson = document.querySelector("#retry-lab, #rollback-lesson, #fence-lab, #bundle-lab, #fare-lab, #invitation-lab, #rust-lab, #inbox-lab, #garden-lab, #print-lab");
if (bar) {
  const button = bar.querySelector("button");
  const status = bar.querySelector('[role="status"]');
  const link = document.querySelector('link[rel="alternate"][type="text/markdown"]');
  const fallback = document.createElement("textarea");
  fallback.hidden = true;
  fallback.readOnly = true;
  fallback.setAttribute("aria-label", "Markdown for manual copying");
  bar.append(fallback);
  let text, summary = "", generation = 0, failure = "";
  if (lesson) {
    const note = document.createElement("small");
    note.textContent = "Copy to Markdown includes only the published page. After you run the exercise, use Preview guided results below it to include them.";
    bar.append(note);
  }
  const results = document.createElement("details");
  const label = document.createElement("summary");
  label.textContent = "Preview guided results";
  const preview = document.createElement("pre");
  const include = document.createElement("button");
  include.type = "button";
  include.textContent = "Copy with guided results";
  const only = document.createElement("button");
  only.type = "button";
  only.textContent = "Copy results only";
  const feedback = document.createElement("span");
  feedback.setAttribute("aria-live","polite");
  const note = document.createElement("p");
  note.textContent = "Copy these results alone or include the page. Edits, workspace runs and raw traces stay out of the copy.";
  results.append(label, note, include, only, feedback, preview);
  results.addEventListener("toggle", () => {
    if (results.open && !results.hidden) include.scrollIntoView({block:"nearest"});
  });
  results.hidden = true;
  if (lesson) {
    const local = document.createElement("div");
    local.className = "page-copy guided-copy";
    local.append(results);
    lesson.after(local);
  }

  function clear() {
    generation++;
    status.textContent = failure;
    feedback.textContent = failure;
    fallback.hidden = true;
    fallback.value = "";
  }
  document.addEventListener("guided-summary", event => {
    clear();
    summary = event.detail;
    preview.textContent = summary;
    results.hidden = !summary;
    results.open = false;
  });
  async function copy(payload, message, confirmation) {
    clear();
    const current = generation;
    const originalFocus = document.activeElement;
    try {
      await navigator.clipboard.writeText(payload);
      if (current === generation) message.textContent = confirmation;
    } catch {
      if (current !== generation) return;
      message.after(fallback);
      fallback.value = payload;
      fallback.hidden = false;
      if (document.activeElement === originalFocus) {
        fallback.focus();
        fallback.select();
        message.textContent = "Clipboard unavailable. Copy the selected text.";
      } else {
        message.textContent = "Clipboard unavailable. Copy the text below.";
      }
    }
  }
  button.hidden = false;
  button.disabled = include.disabled = only.disabled = true;
  readArticle(link).then(body => {
    text = body;
    button.onclick = () => copy(text,status,"Markdown copied.");
    include.onclick = () => copy(text+summary,feedback,"Copied with guided results.");
    only.onclick = () => copy(summary,feedback,"Results copied.");
    button.disabled = include.disabled = only.disabled = false;
  }).catch(() => {
    feedback.textContent = status.textContent = failure = "Could not verify this copy. Reload or open View Markdown.";
  });
}

if (lesson) {
  try {
    if (lesson.id === "rollback-lesson") await import("./rollback.js");
    else if (lesson.id === "retry-lab") await import("./retry-window.js");
    else if (lesson.id === "bundle-lab") await import("./bundle.js");
    else if (lesson.id === "invitation-lab") await import("./invitation.js");
    else if (lesson.id === "fare-lab") await import("./top-up.js");
    else if (lesson.id === "rust-lab") await import("./rust-inbox.js");
    else if (lesson.id === "inbox-lab") await import("./inbox.js");
    else if (lesson.id === "garden-lab") await import("./garden.js");
    else if (lesson.id === "print-lab") await import("./print-shop.js");
    else await import("./fencing.js");
  } catch (error) {
    lesson.hidden = true;
    const fallback = document.querySelector("#lesson-fallback");
    if (fallback) fallback.hidden = false;
    const notice = document.createElement("p");
    notice.setAttribute("role", "alert");
    notice.textContent = lesson.id === "invitation-lab"
      ? "The interactive lesson could not load. Open the browser workbench below to step through the invitation model."
      : "The interactive lesson could not load. Reload the page or use the command-line steps below.";
    lesson.before(notice);
    console.warn("Lesson module unavailable", error);
  }
}
