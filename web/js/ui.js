// Outils de présentation partagés. Tout contenu fourni par le catalogue ou par
// l’utilisateur doit passer par textContent ou par e() avant insertion HTML.
const entities = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
export const e = value => String(value ?? "").replace(/[&<>"']/g, char => entities[char]);

export function icon(name) {
  return `<svg class="ico" aria-hidden="true"><use href="#i-${e(name)}"/></svg>`;
}

export function picture(url, fallback = "grid") {
  return url ? `<img src="${e(url)}" alt="">` : icon(fallback);
}

export function initials(label) {
  const words = String(label ?? "").match(/[\p{L}\p{N}]+/gu);
  if (!words) return "?";
  const first = Array.from(words[0]);
  return (first[0] + (words.length > 1 ? Array.from(words[1])[0] : first[1] ?? "")).toUpperCase();
}

export function hue(name) {
  let color = 0;
  for (const char of String(name ?? "")) color = (31 * color + char.codePointAt(0)) % 360;
  return color;
}

// Restaurer l’état exact des contrôles, même en cas d’erreur. Le verrou
// appartient au formulaire ou au bouton et les autres restent disponibles.
export function guard(controls, task) {
  let pending = false;
  return async (...args) => {
    if (pending) return;
    pending = true;
    const enabled = Array.from(controls()).filter(button => !button.disabled);
    enabled.forEach(button => { button.disabled = true; });
    try {
      return await task(...args);
    } finally {
      enabled.forEach(button => { button.disabled = false; });
      pending = false;
    }
  };
}

export function uiTools(doc, host) {
  const $ = (selector, root = doc) => root.querySelector(selector);
  const all = (selector, root = doc) => Array.from(root.querySelectorAll(selector));

  function toast(title, detail = "", kind = "ok") {
    const node = doc.createElement("div");
    node.className = "toast " + kind;
    node.innerHTML = `<div class="toast-icon">${icon({ ok: "check", err: "close" }[kind] || "zap")}</div>
      <div><div class="toast-title">${e(title)}</div>
      ${detail ? `<div class="toast-msg">${e(detail)}</div>` : ""}</div>`;
    $("#toasts").appendChild(node);
    host.setTimeout(() => {
      node.classList.add("out");
      host.setTimeout(() => node.remove(), 260);
    }, 4200);
  }

  // Une opération asynchrone ne peut fermer que le dialogue qui l’a lancée.
  let current = null;
  function close(dialog = current) {
    if (!dialog || current !== dialog) return;
    current = null;
    $("#modalRoot").innerHTML = "";
    $("#shell").inert = false;
    dialog.origin?.focus({ preventScroll: true });
  }
  function show(markup, sessionId = null) {
    const dialog = { origin: current?.origin ?? doc.activeElement, sessionId };
    current = dialog;
    $("#modalRoot").innerHTML = `<div class="modal-backdrop">${markup}</div>`;
    $("#shell").inert = true;
    const backdrop = $("#modalRoot .modal-backdrop");
    backdrop.onclick = event => {
      if (event.target === backdrop || event.target.closest(".modal-close")) close(dialog);
    };
    $("#modalRoot .modal-close").focus();
    return dialog;
  }
  const modal = { show, close, get current() { return current; } };
  return { $, all, modal, toast, host, doc };
}

export function imageFailure(img) {
  const cover = img.closest(".card-cover");
  img.remove();
  // Si la jaquette Steam manque, essayer l’icône, puis les initiales.
  if (!cover) return;
  cover.classList.add("card-cover--icon");
  const alternate = cover.querySelector("img.icon");
  if (alternate) alternate.style.display = "block";
  else cover.querySelector(".cover-fb").style.display = "grid";
}
