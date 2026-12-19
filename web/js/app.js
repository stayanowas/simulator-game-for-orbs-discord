/* ═══════════════════════════════════════════════════════════════════
   Orbs — logique de l'interface
   ═══════════════════════════════════════════════════════════════════ */

// Pour suivre le démarrage, partir de start() en fin de fichier. Les fonctions
// bind… associent les actions aux boutons. Les fonctions render… actualisent les vues.
// $ trouve le premier élément HTML correspondant au sélecteur, $$ les trouve tous.
const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

const PAGE_SIZE = 60;

window.addEventListener("error", (event) => {
  if (event.target instanceof HTMLImageElement) {
    if (event.target.classList.contains("art")) cardImgError(event.target);
    else event.target.remove();
  } else {
    api("debug_log", String(event.message));
  }
}, true);
window.addEventListener("unhandledrejection", (event) => api("debug_log", String(event.reason)));

// Les vues partagent cette copie des données reçues de Rust. Elle conserve aussi
// les choix temporaires de navigation, la recherche et la fenêtre de dialogue ouverte.
const state = {
  ready: false,
  settings: {},
  counts: { games: 0, favorites: 0, recents: 0, presets: 0 },
  favorites: new Set(),
  recents: [],
  presets: [],
  discord: { running: false, ipc: false, pipes: [] },
  library: { state: "loading", count: 0, progress: 0 },
  // running désigne la présence Discord ou, à défaut, la dernière simulation active.
  // runningGames contient toutes les simulations, y compris celles d’un même jeu.
  running: null,
  runningGames: [],
  view: "home",
  tab: "all",
  query: "",
  offset: 0,
  items: [],
  hasMore: false,
  loading: false,
  seq: 0,
  selected: null,
  timerId: null,
  previewTimer: null,
  previewIcon: null,
  previewName: null,
  dataDir: "",
  _countsSig: "",
  tick: 0,
};

/* ─────────────────────────── Utilitaires ─────────────────────────── */
// Avant d’insérer un nom de jeu dans du HTML, protéger les caractères spéciaux
// pour que le navigateur affiche le nom comme du texte.
function esc(value) {
  return String(value == null ? "" : value)
    .replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;").replace(/'/g, "&#39;");
}

function icon(name, cls = "") {
  return `<svg class="ico ${cls}"><use href="#i-${name}"/></svg>`;
}

function fmtNum(n) {
  try { return Number(n || 0).toLocaleString(state.settings.lang === "en" ? "en-US" : "fr-FR"); }
  catch (_) { return String(n || 0); }
}

function fmtTime(seconds) {
  seconds = Math.max(0, Math.floor(seconds || 0));
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  const s = seconds % 60;
  const mm = String(m).padStart(2, "0");
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}

// Si la jaquette manque, les initiales et la teinte calculée à partir du nom
// donnent au jeu une vignette reconnaissable à chaque chargement.
function initials(name) {
  const words = String(name || "?").replace(/[^\p{L}\p{N} ]/gu, " ").trim().split(/\s+/);
  if (!words[0]) return "?";
  if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
  return (words[0][0] + words[1][0]).toUpperCase();
}

function hashHue(name) {
  let h = 0;
  for (const ch of String(name || "")) h = (h * 31 + ch.charCodeAt(0)) % 360;
  return h;
}

// Les commandes passent par bridge.js. En cas d’exception, les boutons peuvent
// traiter l’erreur comme un refus de la commande en vérifiant le champ ok.
async function api(name, ...args) {
  try {
    return await window.orbs.call(name, ...args);
  } catch (error) {
    return { ok: false, code: "js_error", message: String(error) };
  }
}

/* ─────────────────────────── Toasts ─────────────────────────── */
function toast(title, message = "", kind = "info") {
  const root = $("#toasts");
  const el = document.createElement("div");
  el.className = `toast ${kind}`;
  const ico = kind === "ok" ? "check" : kind === "err" ? "close" : "zap";
  el.innerHTML = `
    <div class="toast-icon">${icon(ico)}</div>
    <div>
      <div class="toast-title">${esc(title)}</div>
      ${message ? `<div class="toast-msg">${esc(message)}</div>` : ""}
    </div>`;
  root.appendChild(el);
  setTimeout(() => {
    el.classList.add("out");
    setTimeout(() => el.remove(), 260);
  }, 4200);
}

/* ─────────────────────────── Navigation ─────────────────────────── */
function navActive(btn) {
  const nav = btn.dataset.nav;
  const tab = btn.dataset.tab || "all";
  if (nav === "favorites") return state.view === "library" && state.tab === "favorites";
  if (nav === "library") return state.view === "library" && state.tab === tab;
  if (nav === "home") return state.view === "home";
  return state.view === nav;
}

function refreshNav() {
  $$("#mainNav .nav-item, .sidebar .nav .nav-item").forEach((btn) => {
    btn.classList.toggle("active", navActive(btn));
  });
  const crumbKey = state.view === "library"
    ? (state.tab === "favorites" ? "favorites" : state.tab === "recents" ? "recents" : "library")
    : state.view;
  $("#crumb").textContent = t("crumb." + crumbKey);
}

// Les favoris et les jeux récents partagent la grille de la bibliothèque.
// Changer d’onglet renouvelle son contenu, même quand la vue reste la même.
function go(view, tab) {
  if (view === "favorites") { view = "library"; tab = "favorites"; }
  if (view === "library" && !tab) tab = "all";

  const changed = state.view !== view || (view === "library" && state.tab !== tab);
  state.view = view;
  if (view === "library") state.tab = tab;

  $$(".view").forEach((v) => v.classList.toggle("active", v.dataset.view === view));
  refreshNav();
  $("#main").scrollTop = 0;

  if (view === "library" && changed) openLibrary(tab);
  if (view === "custom") { renderPresets(); updatePreview(); }
  if (view === "diagnostics") loadDiagnostics();
  if (view === "quests") loadDiscordQuests();
  if (view === "settings") syncSettingsUI();
}

/* ─────────────────────────── Discord / badges ─────────────────────────── */
// Le voyant indique si Orbs a trouvé le canal local qui permet de parler à Discord.
function renderDiscord() {
  const d = state.discord || {};
  const ok = !!d.ipc;
  const pill = $("#connPill");
  pill.classList.toggle("ok", ok);
  pill.classList.toggle("warn", !ok);
  $("#connText").textContent = ok
    ? (state.settings.lang === "en" ? "Discord connected" : "Discord connecté")
    : (state.settings.lang === "en" ? "Discord offline" : "Discord hors ligne");

  const chip = $("#discordChip");
  chip.classList.toggle("ok", ok);
  chip.classList.toggle("warn", !ok);
  $("#discordChipTitle").textContent = "Discord";
  $("#discordChipSub").textContent = ok
    ? `${t("diag.on")}${d.pipes && d.pipes.length ? " · " + d.pipes[0] : ""}`
    : t("diag.stopped");
}

// La signature évite de réécrire les compteurs à chaque vérification de l’état.
function updateCounts() {
  const signature = [state.counts.games, state.counts.favorites, state.counts.recents, state.counts.presets,
    state.discord && state.discord.ipc ? 1 : 0].join(":");
  if (signature === state._countsSig) return;
  state._countsSig = signature;
  $("#badgeLibrary").textContent = fmtNum(state.counts.games);
  $("#badgeFavorites").textContent = fmtNum(state.counts.favorites);
  $("#badgeRecents").textContent = fmtNum(state.counts.recents);
  $("#badgePresets").textContent = fmtNum(state.counts.presets);
  $("#tabCountAll").textContent = fmtNum(state.counts.games);
  $("#tabCountFav").textContent = fmtNum(state.counts.favorites);
  $("#tabCountRecent").textContent = fmtNum(state.counts.recents);
  renderHeroPills();
}

function renderHeroPills() {
  const root = $("#heroPills");
  if (!root) return;
  const ok = state.discord && state.discord.ipc;
  root.innerHTML = `
    <span class="pill ${ok ? "ok" : "warn"}"><span class="dot"></span>${
      ok ? (state.settings.lang === "en" ? "Discord connected" : "Discord connecté")
         : (state.settings.lang === "en" ? "Discord offline" : "Discord hors ligne")}</span>
    <span class="pill">${fmtNum(state.counts.games)} ${state.settings.lang === "en" ? "games" : "jeux"}</span>
    <span class="pill">${icon("shield")}${state.settings.lang === "en" ? "100% local" : "100 % local"}</span>`;
}

/* ─────────────────────────── En cours ─────────────────────────── */
function artHTML(item, cls = "") {
  if (!item) return `<div class="${cls}">${icon("grid")}</div>`;
  if (item.banner && item.kind !== "icon") return `<div class="${cls}"><img src="${esc(item.banner)}" alt=""></div>`;
  if (item.icon) return `<div class="${cls}"><img src="${esc(item.icon)}" alt=""></div>`;
  return `<div class="${cls}">${icon("grid")}</div>`;
}

function clockTime(date) {
  return [date.getHours(), date.getMinutes()].map((n) => String(n).padStart(2, "0")).join(":");
}

function deadlineLabel(date) {
  const today = date.toDateString() === new Date().toDateString();
  return t(today ? "timer.today" : "timer.tomorrow", { time: clockTime(date) });
}

// Cet aperçu suit la saisie. Seule la validation demande à Rust de programmer
// l’arrêt. Une heure déjà atteinte correspond à la prochaine occurrence.
function updateTimerHint(prefix) {
  const minutes = $("#" + prefix + "Duration");
  const hint = $("#" + prefix + "TimerHint");
  if (!minutes || !hint) return;
  if (minutes.disabled) {
    const time = $("#" + prefix + "StopAt").value;
    hint.textContent = time
      ? t(time <= clockTime(new Date()) ? "timer.tomorrow" : "timer.today", { time })
      : t("timer.time");
    return;
  }
  const value = Number(minutes.value);
  if (value === 0 && prefix !== "s") hint.textContent = t("timer.none");
  else if (Number.isInteger(value) && value >= 1 && value <= 1440)
    hint.textContent = deadlineLabel(new Date(Date.now() + value * 60000));
  else hint.textContent = t("timer.invalid");
}

// Désactiver le champ masqué évite qu’une ancienne valeur invalide bloque
// le formulaire quand on passe d’une durée à une heure précise.
function setTimerMode(prefix, byClock) {
  const minutes = $("#" + prefix + "Duration");
  const clock = $("#" + prefix + "StopAt");
  if (byClock && !clock.value) clock.value = clockTime(new Date(Date.now() + 15 * 60000));
  minutes.disabled = byClock;
  clock.disabled = !byClock;
  minutes.setCustomValidity("");
  clock.setCustomValidity("");
  $("#" + prefix + "MinutesField").classList.toggle("hidden", byClock);
  clock.classList.toggle("hidden", !byClock);
  for (const [mode, active] of [["In", !byClock], ["At", byClock]]) {
    const button = $("#" + prefix + "Mode" + mode);
    button.classList.toggle("active", active);
    button.setAttribute("aria-pressed", String(active));
  }
  updateTimerHint(prefix);
}

// Le préfixe distingue trois copies du même formulaire de minuterie.
// « p » correspond au processus manuel, « m » à la fiche du jeu et « s » à une session en cours.
function mountTimer(prefix, timer = {}) {
  const editing = prefix === "s";
  const minutes = Number(timer.durationMinutes) || (editing ? 15 : 0);
  const localTime = timer.stopAt || "";
  $("#" + prefix + "Schedule").innerHTML = `
    <div class="schedule field">
      ${editing ? "" : `<span class="field-label" data-i18n="timer.title">${t("timer.title")}</span>`}
      <div class="schedule-line">
        <div class="segmented">
          <button type="button" id="${prefix}ModeIn" data-i18n="timer.in">${t("timer.in")}</button>
          <button type="button" id="${prefix}ModeAt" data-i18n="timer.at">${t("timer.at")}</button>
        </div>
        <label id="${prefix}MinutesField" class="minutes-field">
          <input id="${prefix}Duration" type="number" min="${editing ? 1 : 0}" max="1440"
            step="1" value="${minutes}" required aria-label="${t("timer.minutes")}">
          <span>min</span>
        </label>
        <input id="${prefix}StopAt" type="time" step="60" required class="hidden"
          value="${esc(localTime)}" aria-label="${t("timer.time")}">
      </div>
      <span class="field-hint" id="${prefix}TimerHint" aria-live="polite"></span>
    </div>`;
  $("#" + prefix + "ModeIn").onclick = () => setTimerMode(prefix, false);
  $("#" + prefix + "ModeAt").onclick = () => setTimerMode(prefix, true);
  for (const id of ["Duration", "StopAt"]) {
    const field = $("#" + prefix + id);
    field.oninput = () => {
      field.setCustomValidity("");
      updateTimerHint(prefix);
    };
  }
  setTimerMode(prefix, !!timer.stopAt);
}

// Rust reçoit soit une durée en minutes, soit une heure locale avec une durée nulle.
// Avant le lancement, zéro sans heure laisse la session active sans limite de temps.
// Pendant la simulation, un bouton distinct permet de retirer le minuteur.
function readTimer(prefix) {
  const duration = $("#" + prefix + "Duration");
  const clock = $("#" + prefix + "StopAt");
  const field = duration.disabled ? clock : duration;
  const minutes = Number(duration.value);
  const valid = duration.disabled
    ? /^([01]\d|2[0-3]):[0-5]\d$/.test(clock.value)
    : duration.value !== "" && Number.isInteger(minutes) && minutes >= (prefix === "s" ? 1 : 0) && minutes <= 1440;
  field.setCustomValidity(valid ? "" : t("timer.invalid"));
  if (!field.reportValidity()) return null;
  return duration.disabled ? { durationMinutes: 0, stopAt: clock.value } : { durationMinutes: minutes };
}

// L’identifiant de session distingue deux lancements du même jeu. Un réglage
// ne doit jamais s’appliquer à toutes les fenêtres qui portent le même nom.
function openTimer(instanceId) {
  const session = state.runningGames.find((r) => r.instanceId === instanceId);
  if (!session) return;
  state.timerId = instanceId;
  $("#modalRoot").innerHTML = `
    <div class="modal-backdrop" id="timerBackdrop">
      <form class="modal timer-modal" id="timerForm" role="dialog" aria-modal="true" aria-labelledby="timerTitle">
        <button type="button" class="modal-close" id="timerClose" aria-label="${t("common.close")}">${icon("close")}</button>
        <h2 id="timerTitle">${t("timer.title")}</h2>
        <p class="timer-game">${esc(session.name)} · PID ${Number(session.pid)}</p>
        <div id="sSchedule"></div>
        <div class="timer-actions">
          ${session.deadline ? `<button type="button" class="btn btn--ghost" id="removeTimer">${t("timer.remove")}</button>` : ""}
          <button class="btn btn--primary" type="submit">${icon("clock")}${t("timer.set")}</button>
        </div>
      </form>
    </div>`;
  mountTimer("s", session);
  $("#timerClose").onclick = closeModal;
  $("#timerBackdrop").onclick = (e) => { if (e.target === e.currentTarget) closeModal(); };
  const form = $("#timerForm");
  let pending = false;
  async function save(timer) {
    if (pending || !timer) return;
    pending = true;
    const result = await api("schedule_game", instanceId, timer);
    pending = false;
    // Pendant l’attente, la session a pu se terminer ou un autre dialogue s’ouvrir.
    if (state.timerId !== instanceId) return;
    if (!result?.ok) {
      toast(t("toast.error"), result?.message || t("timer.done"), "err");
      return;
    }
    closeModal();
    state.running = result.running;
    state.runningGames = result.runningGames;
    renderNowPlaying();
    const updated = state.runningGames.find((r) => r.instanceId === instanceId);
    if (!updated) return;
    const message = updated.deadline
      ? deadlineLabel(new Date(updated.deadline * 1000)) : t("timer.removed");
    toast(message, session.name, "ok");
  }
  form.onsubmit = (event) => {
    event.preventDefault();
    return save(readTimer("s"));
  };
  if (session.deadline) $("#removeTimer").onclick = () => save({ durationMinutes: 0 });
  const input = $(session.stopAt ? "#sStopAt" : "#sDuration");
  input.focus();
  if (!session.stopAt) input.select();
}

// Construire une ligne par activité. Si une session vient de se terminer,
// fermer aussi son éditeur de minuteur pour éviter un réglage sans effet.
function renderNowPlaying() {
  const root = $("#nowPlaying");
  const games = Array.isArray(state.runningGames) ? state.runningGames.slice() : [];
  if (state.timerId && !games.some((game) => game.instanceId === state.timerId)) {
    closeModal();
    toast(t("timer.done"));
  }
  if (state.running && state.running.kind === "rpc") games.unshift(state.running);
  else if (!games.length && state.running) games.push(state.running);
  $$("[data-play]").forEach((button) => {
    const game = state.items.find((item) => String(item.id) === String(button.dataset.play));
    if (!game) return;
    const active = !game.exe && state.running && state.running.kind === "rpc" &&
      String(state.running.gameId) === String(game.id);
    button.classList.toggle("is-running", !!active);
    button.title = t(active ? "common.stop" : "common.launch");
    button.innerHTML = icon(active ? "stop" : "play");
  });
  if (!games.length) { root.innerHTML = ""; return; }

  const processCount = games.filter((game) => game.kind === "process").length;
  const heading = processCount ? `
    <div class="section-head process-running-head">
      <h2>${esc(t("now.activeCount", { count: processCount }))}</h2>
      <button class="btn btn--danger" data-stop-all-processes>${icon("stop")}<span>${t("now.stopAll")}</span></button>
    </div>` : "";
  root.innerHTML = heading + games.map((r) => {
    const elapsed = Math.max(0, Math.floor(Date.now() / 1000) - (r.started || 0));
    const art = r.icon
      ? `<img src="${esc(r.icon)}" alt="">`
      : r.banner ? `<img src="${esc(r.banner)}" alt="">` : icon("zap");
    const isProcess = r.kind === "process";
    const detail = isProcess
      ? [r.relativeExe || r.exe, r.pid ? "PID " + r.pid : ""].filter(Boolean).join(" · ")
      : [r.details, r.state].filter(Boolean).join(" · ");
    // Après une modification, le délai repart de la validation. L’heure de fin
    // fournie par Rust passe donc avant le calcul basé sur le lancement.
    const deadline = isProcess ? Number(r.deadline) || (Number(r.durationMinutes) > 0
      ? (Number(r.started) || 0) + Number(r.durationMinutes) * 60 : 0) : 0;
    const timerLabel = deadline ? t("timer.end", { time: clockTime(new Date(deadline * 1000)) }) : t("timer.button");
    const timerButton = isProcess ? `
      <button class="btn btn--ghost${deadline ? " timer-active" : ""}" data-schedule-game="${esc(r.instanceId)}" aria-label="${esc(timerLabel + " · " + r.name)}">
        ${icon("clock")}<span>${esc(timerLabel)}</span>
      </button>` : "";
    const remaining = deadline ? `
      <div class="now-remaining">${esc(t("now.remaining"))} <span data-now-remaining data-deadline="${deadline}">${fmtTime(Math.max(0, deadline - Math.floor(Date.now() / 1000)))}</span></div>` : "";
    const stop = isProcess
      ? `<button class="btn btn--danger" data-stop-game="${esc(r.instanceId)}" aria-label="${esc(t("now.stopInstance", { name: r.name, pid: r.pid || "—" }))}">${icon("stop")}<span>${t("now.stop")}</span></button>`
      : `<button class="btn btn--danger" data-stop-presence="1">${icon("stop")}<span>${t("now.stop")}</span></button>`;
    return `
      <div class="now">
        <div class="now-art">${art}</div>
        <div class="now-body">
          <div class="now-kicker"><span class="pulse-dot"></span>${t("now.playing")} · ${isProcess ? t("now.method.process") : t("now.method.rpc")}</div>
          <div class="now-name">${esc(r.name || "—")}</div>
          <div class="now-meta">${esc(detail || (r.appId ? "App ID " + r.appId : (r.exe || "")))}</div>
        </div>
        <div class="now-time-group"><div class="now-timer" data-now-timer data-started="${Number(r.started) || 0}">${fmtTime(elapsed)}</div>${remaining}</div>
        ${timerButton}${stop}
      </div>`;
  }).join("");

  $$("[data-schedule-game]", root).forEach((button) => {
    button.onclick = () => openTimer(button.dataset.scheduleGame);
  });
  $$("[data-stop-game]", root).forEach((button) => {
    button.onclick = () => stopGame(button.dataset.stopGame);
  });
  $$("[data-stop-presence]", root).forEach((button) => {
    button.onclick = stopPresence;
  });
  $$("[data-stop-all-processes]", root).forEach((button) => {
    button.onclick = async () => {
      button.disabled = true;
      try { await stopAllProcesses(); }
      finally { button.disabled = false; }
    };
  });
}

// Le décompte à l’écran se recale sur l’horloge, même après une pause de l’interface.
// Rust arrête lui-même le processus à l’échéance. Les dates reçues sont en secondes
// depuis 1970, alors que Date.now() mesure des millisecondes.
function tickTimer() {
  state.tick++;
  const minute = Math.floor(Date.now() / 60000);
  if (state.hintMinute !== minute) {
    state.hintMinute = minute;
    if (state.timerId) updateTimerHint("s");
    if (state.selected?.exe) updateTimerHint("m");
    if (state.view === "custom") updateTimerHint("p");
  }
  $$("[data-now-timer]").forEach((timer) => {
    const started = Number(timer.dataset.started) || 0;
    timer.textContent = fmtTime(Math.max(0, Math.floor(Date.now() / 1000) - started));
  });
  $$("[data-now-remaining]").forEach((timer) => {
    timer.textContent = fmtTime(Math.max(0, Number(timer.dataset.deadline) - Math.floor(Date.now() / 1000)));
  });
  const pv = $("#pvTime");
  if (pv) {
    const hours = Math.max(0, Math.min(87600, Number(state.settings.playtime_hours) || 0));
    pv.textContent = fmtTime(hours * 3600 + state.tick);
  }
}

/* ─────────────────────────── Récents ─────────────────────────── */
// La page d’accueil affiche les douze dernières entrées. Un clic sur une ancienne
// simulation remet ses réglages dans le formulaire avant un éventuel lancement.
function renderRecents() {
  const root = $("#recentRow");
  if (!root) return;
  if (!state.recents.length) {
    root.innerHTML = `<div class="empty-inline">${t("empty.recent")}</div>`;
    return;
  }
  root.innerHTML = state.recents.slice(0, 12).map((r) => {
    const art = r.icon
      ? `<img src="${esc(r.icon)}" alt="">`
      : r.banner ? `<img src="${esc(r.banner)}" alt="">` : icon("grid");
    return `<div class="recent-card" data-recent="${esc(r.id)}">
      <div class="recent-art">${art}</div>
      <div style="min-width:0">
        <div class="recent-name">${esc(r.name || "?")}</div>
        <div class="recent-sub">${esc(r.exe || "App ID " + (r.id || "").slice(-6))}</div>
      </div>
    </div>`;
  }).join("");

  $$("[data-recent]", root).forEach((card) => {
    card.onclick = async () => {
      const id = card.dataset.recent;
      const game = state.recents.find((r) => String(r.id) === String(id));
      if (game && game.method === "process") { openCustomWith(game); return; }
      if (game && game.appId) { openCustomWith(game); return; }
      const res = await api("get_game", id);
      if (res && res.ok) openGame(res);
      else if (game) openCustomWith({ id: game.id, name: game.name, icon: game.icon, appId: game.id });
    };
  });
}

/* ─────────────────────────── Bibliothèque ─────────────────────────── */
function skeletonGrid(count = 12) {
  $("#grid").innerHTML = Array.from({ length: count }, () => `<div class="skeleton"></div>`).join("");
  $("#gridEmpty").classList.add("hidden");
}

function cardHTML(g) {
  const hue = hashHue(g.name);
  const hasArt = !!g.steam && !!g.portrait;
  const fav = state.favorites.has(String(g.id)) || g.fav;
  const exe = g.exe || "";
  const isRunning = !exe && state.running && state.running.kind === "rpc" &&
    String(state.running.gameId) === String(g.id);
  const coverInner = hasArt
    ? `<img class="art" loading="lazy" decoding="async" src="${esc(g.portrait)}" alt="">
       <img class="icon" src="${esc(g.icon || "")}" alt="" style="display:none">`
    : (g.icon
        ? `<img class="icon" loading="lazy" decoding="async" src="${esc(g.icon)}" alt="">`
        : `<div class="card-init" style="--hue:${hue}">${esc(initials(g.name))}</div>`);

  return `<article class="game-card" data-id="${esc(g.id)}">
    <div class="card-cover ${hasArt ? "" : "card-cover--icon"}" style="--hue:${hue}">
      <div class="cover-fb" style="--hue:${hue}"><span class="card-init" style="--hue:${hue}">${esc(initials(g.name))}</span></div>
      ${coverInner}
      <div class="card-veil"></div>
      <button class="card-fav ${fav ? "is-fav" : ""}" data-fav="${esc(g.id)}" title="${t("detail.fav")}">${icon("star")}</button>
      <button class="card-play ${isRunning ? "is-running" : ""}" data-play="${esc(g.id)}" title="${t(isRunning ? "common.stop" : "common.launch")}">${icon(isRunning ? "stop" : "play")}</button>
      <span class="card-exe ${exe ? "" : "none"}">${esc(exe || t("card.noExe"))}</span>
    </div>
    <div class="card-info">
      <div class="card-name">${esc(g.name)}</div>
      <div class="card-sub">${g.steam ? "Steam · " + esc(g.steam) : "App ID · " + esc((g.id || "").slice(-6))}</div>
    </div>
  </article>`;
}

function cardImgError(img) {
  const cover = img.closest(".card-cover");
  if (!cover) return;
  img.remove();
  cover.classList.add("card-cover--icon");
  const ic = cover.querySelector("img.icon");
  if (ic) ic.style.display = "block";
  else {
    const fb = cover.querySelector(".cover-fb");
    if (fb) fb.style.display = "grid";
  }
}

async function openLibrary(tab) {
  state.tab = tab || "all";
  state.query = "";
  state.offset = 0;
  state.items = [];
  const input = $("#searchInput");
  input.value = "";
  $(".search-field").classList.remove("has-value");
  $$("#tabs .tab").forEach((b) => b.classList.toggle("active", b.dataset.tab === state.tab));
  refreshNav();
  skeletonGrid();
  await fetchPage(true);
}

async function fetchPage(reset) {
  // Le défilement attend la page précédente pour éviter les doublons.
  // Une nouvelle recherche ou un changement d’onglet peut partir immédiatement.
  if (state.loading && !reset) return;
  state.loading = true;
  if (reset) state.offset = 0;
  const seq = ++state.seq;
  const query = state.query;
  const tab = state.tab;
  const offset = state.offset;

  const res = await api("search_games", query, tab, offset, PAGE_SIZE);
  // Si une requête plus récente a changé le numéro, cette réponse est périmée.
  // Seule la dernière requête peut modifier la grille et libérer state.loading.
  if (seq !== state.seq) return;

  if (!res || !res.items) {
    state.loading = false;
    if (state.library.state === "loading") { skeletonGrid(); return; }
    $("#grid").innerHTML = "";
    $("#gridEmpty").classList.remove("hidden");
    $("#loadMore").classList.add("hidden");
    return;
  }

  const items = res.items;
  if (reset) {
    state.items = items;
    $("#grid").innerHTML = items.map(cardHTML).join("");
  } else {
    state.items = state.items.concat(items);
    $("#grid").insertAdjacentHTML("beforeend", items.map(cardHTML).join(""));
  }
  state.offset = state.items.length;
  state.hasMore = !!res.hasMore;

  if (!state.items.length) {
    const title = state.tab === "favorites" ? t("empty.favorites")
      : state.tab === "recents" ? t("empty.recent")
      : state.query ? t("library.emptyTitle") : t("empty.library");
    $("#gridEmpty h3").textContent = title;
    $("#gridEmpty p").textContent = state.tab === "all" && state.query ? t("library.emptySub") : "";
  }
  $("#gridEmpty").classList.toggle("hidden", state.items.length > 0);
  $("#loadMore").classList.toggle("hidden", !state.hasMore);
  state.loading = false;
}

// Écouter les clics sur la grille une seule fois permet de gérer aussi les cartes
// ajoutées au défilement. Les boutons d’une carte ont priorité sur l’ouverture de sa fiche.
function bindGrid() {
  const grid = $("#grid");
  grid.addEventListener("click", async (event) => {
    const favBtn = event.target.closest("[data-fav]");
    if (favBtn) {
      event.stopPropagation();
      await toggleFavorite(favBtn.dataset.fav);
      return;
    }
    const playBtn = event.target.closest("[data-play]");
    if (playBtn) {
      event.stopPropagation();
      await quickLaunch(playBtn.dataset.play);
      return;
    }
    const card = event.target.closest(".game-card");
    if (card) openGameById(card.dataset.id);
  });
}

// Après confirmation de Rust, répercuter la même étoile partout où le jeu apparaît.
// Dans les favoris, retirer un jeu change aussi les résultats de la recherche.
async function toggleFavorite(id) {
  const res = await api("toggle_favorite", String(id));
  if (!res || !res.ok) return;
  if (res.fav) state.favorites.add(String(id)); else state.favorites.delete(String(id));
  state.counts.favorites = res.count;
  $$(`[data-fav="${CSS.escape(String(id))}"]`).forEach((btn) => {
    btn.classList.toggle("is-fav", !!res.fav);
  });
  updateCounts();
  if (state.view === "library" && state.tab === "favorites") fetchPage(true);
  toast(res.fav ? t("toast.fav") : t("toast.unfav"), "", "ok");
}

/* ─────────────────────────── Détail d'un jeu ─────────────────────────── */
async function openGameById(id) {
  const recent = state.items.find((item) => String(item.id) === String(id));
  if (recent && recent.method === "process") { openCustomWith(recent); return; }
  const res = await api("get_game", id);
  if (res && res.ok) openGame(res);
}

// La fiche propose la présence Discord pour chaque jeu. Le bouton de simulation
// et son minuteur apparaissent lorsque le catalogue fournit un nom de fichier .exe.
function openGame(g) {
  state.selected = g;
  const hue = hashHue(g.name);
  const fav = state.favorites.has(String(g.id)) || g.fav;
  const heroArt = g.banner && g.steam;
  const rpcRunning = state.running && state.running.kind === "rpc" && String(state.running.gameId) === String(g.id);
  const root = $("#modalRoot");
  root.innerHTML = `
    <div class="modal-backdrop" data-close="1">
      <div class="modal" role="dialog" aria-modal="true">
        <button class="modal-close" data-close="1" aria-label="${t("common.close")}">${icon("close")}</button>
        <div class="detail-hero ${heroArt ? "" : "no-art"}" ${heroArt ? `style="background-image:url('${esc(g.banner)}')"` : ""}>
          <div class="detail-id">
            <div class="detail-icon">${g.icon ? `<img src="${esc(g.icon)}" alt="">` : `<span class="card-init" style="--hue:${hue}">${esc(initials(g.name))}</span>`}</div>
            <div class="detail-titles">
              <div class="detail-name">${esc(g.name)}</div>
              <div class="detail-badges">
                <span class="chip accent">${t("detail.rpc")}</span>
                <span class="chip">${esc(g.id)}</span>
                ${g.steam ? `<span class="chip">Steam ${esc(g.steam)}</span>` : ""}
              </div>
            </div>
          </div>
        </div>
        <div class="detail-body">
          <div class="form-row">
            <label class="field">
              <span class="field-label">${t("custom.details")}</span>
              <input id="mDetails" maxlength="128" placeholder="${t("detail.detailsPh")}" value="${esc(g.details || "")}">
            </label>
            <label class="field">
              <span class="field-label">${t("custom.state")}</span>
              <input id="mState" maxlength="128" placeholder="${t("detail.statePh")}" value="">
            </label>
          </div>
          ${g.exe ? '<div id="mSchedule"></div>' : ""}
          <div class="detail-actions">
            ${g.exe ? `<button class="btn btn--primary" id="mLaunch">${icon("cpu")}<span>${t("process.launch")}</span></button>` : ""}
            <button class="btn ${g.exe ? "btn--ghost" : "btn--primary"}" id="mPresence">${icon(rpcRunning ? "stop" : "play")}<span>${t(rpcRunning ? "common.stop" : "detail.launch")}</span></button>
            <button class="iconbtn ${fav ? "is-fav" : ""}" id="mFav" title="${t("detail.fav")}" style="${fav ? "color:#ffd36b;border-color:rgba(255,211,107,.35)" : ""}">${icon("star")}</button>
          </div>
          <p class="detail-hint">${g.exe ? `${t("detail.exe")} : <b>${esc(g.exe)}</b> — ` : ""}${g.exe ? t("detail.hint") : t("detail.noExe")}</p>
        </div>
      </div>
    </div>`;

  const backdrop = $("#modalRoot .modal-backdrop");
  backdrop.addEventListener("click", (e) => {
    const closeTarget = e.target.closest("[data-close]");
    if (closeTarget && (closeTarget.classList.contains("modal-close") || e.target === backdrop)) closeModal();
  });
  $("#mFav").onclick = async () => {
    await toggleFavorite(g.id);
    const nowFav = state.favorites.has(String(g.id));
    $("#mFav").style.color = nowFav ? "#ffd36b" : "";
    $("#mFav").style.borderColor = nowFav ? "rgba(255,211,107,.35)" : "";
  };
  const processButton = $("#mLaunch");
  if (processButton) {
    mountTimer("m");
    processButton.onclick = () => {
      const timer = readTimer("m");
      if (timer) return launch({
        method: "process", gameId: g.id, name: g.name, exe: g.exe,
        icon: g.icon, banner: g.banner, ...timer,
      });
    };
  }
  $("#mPresence").onclick = () => rpcRunning ? stopPresence() : launch({
    method: "rpc", gameId: g.id, appId: g.id, name: g.name,
    details: $("#mDetails").value.trim(), state: $("#mState").value.trim(),
    icon: g.icon, banner: g.banner,
  });
}

function closeModal() {
  $("#modalRoot").innerHTML = "";
  state.selected = null;
  state.timerId = null;
}

/* ─────────────────────────── Lancement ─────────────────────────── */
async function ensureDiscord() {
  const res = await api("status");
  if (res && res.discord) { state.discord = res.discord; renderDiscord(); renderHeroPills(); }
  if (!state.discord.ipc) {
    toast(t("toast.nodiscord"), t("toast.nodiscordMsg"), "err");
    return false;
  }
  return true;
}

// La présence personnalisée utilise le canal Discord. Une simulation crée un
// processus local et peut donc démarrer même si Discord est fermé.
async function launch(payload) {
  if (payload.method !== "process" && !(await ensureDiscord())) return;
  const res = await api("launch", payload);
  if (!res || !res.ok) {
    const code = res && res.code;
    if (code === "invalid_id") toast(t("toast.invalidId"), t("toast.invalidIdMsg"), "err");
    else toast(t("toast.launchFailed"), (res && res.message) || t("toast.error"), "err");
    return;
  }
  state.running = res.running || null;
  state.runningGames = res.runningGames || state.runningGames;
  renderNowPlaying();
  closeModal();
  const label = payload.name || "—";
  toast(res.code === "stopped" ? t("toast.stopped") : res.code === "process_started" ? t("toast.processStarted") : t("toast.started"), label, "ok");
  await refreshRecents();
}

// Un clic sur Lecture peut ajouter une autre simulation du même jeu.
// Pour un jeu sans exécutable, le bouton active ou coupe sa présence Discord.
async function quickLaunch(id) {
  const g = state.items.find((x) => String(x.id) === String(id));
  if (!g) return;
  if (g.exe) {
    await launch({ method: "process", gameId: g.id, name: g.name, exe: g.exe, icon: g.icon, banner: g.banner,
      ...(g.method === "process" ? { durationMinutes: g.durationMinutes || 0, stopAt: g.stopAt, visibleWindow: !!g.visibleWindow } : {}) });
  } else if (state.running && state.running.kind === "rpc" && String(state.running.gameId) === String(g.id)) {
    await stopPresence();
  } else {
    await launch({ method: "rpc", gameId: g.id, appId: g.id, name: g.name,
      details: "", state: "", icon: g.icon, banner: g.banner });
  }
}

// Les trois commandes d’arrêt ont des cibles distinctes. Elles visent une seule
// simulation, toutes les simulations ou uniquement la présence Discord.
async function stopGame(instanceId) {
  const res = await api("stop_game", String(instanceId));
  if (!res || !res.ok) return;
  state.running = res.running || null;
  state.runningGames = res.runningGames || [];
  renderNowPlaying();
  toast(t("toast.stopped"), res.message || "", "ok");
}

async function stopAllProcesses() {
  const res = await api("stop_all_processes");
  if (!res || !res.ok) {
    toast(t("toast.error"), (res && res.message) || "", "err");
    return;
  }
  state.running = res.running || null;
  state.runningGames = res.runningGames || [];
  renderNowPlaying();
  if (state.selected) closeModal();
  toast(t("toast.processesStopped"), "", "ok");
}

async function stopPresence() {
  const res = await api("stop_presence");
  state.running = res && res.running || null;
  state.runningGames = res && res.runningGames || state.runningGames;
  renderNowPlaying();
  toast(t("toast.stopped"), res && res.message ? res.message : "", "ok");
}

// La commande status fournit les compteurs. La liste détaillée de l’historique
// fait partie des données de démarrage renvoyées par bootstrap.
async function refreshRecents() {
  const res = await api("status");
  if (!res) return;
  state.running = res.running;
  state.runningGames = res.runningGames || [];
  renderNowPlaying();
  state.counts.recents = (res.counts && res.counts.recents) || state.counts.recents;
  updateCounts();
  const boot = await api("bootstrap");
  if (boot && boot.recents) { state.recents = boot.recents; renderRecents(); }
}

/* ─────────────────────────── Personnalisé ─────────────────────────── */
// Une simulation peut aussi posséder un identifiant Discord. Le champ method
// permet de choisir le formulaire qui correspond au lancement d’origine.
function openCustomWith(item) {
  go("custom");
  if (item.method === "process") {
    $("#pName").value = item.name || "";
    $("#pExe").value = item.relativeExe || item.exe || "";
    $("#pDuration").value = String(item.durationMinutes || 0);
    $("#pStopAt").value = item.stopAt || "";
    setTimerMode("p", !!item.stopAt);
    $("#pVisible").checked = !!item.visibleWindow;
    $$("#processForm input").forEach((input) => input.setCustomValidity(""));
    $("#pName").focus();
    return;
  }
  $("#cAppId").value = item.appId || item.id || "";
  $("#cName").value = item.name || "";
  $("#cDetails").value = "";
  $("#cState").value = "";
  $("#cImage").value = "";
  $("#cImageText").value = "";
  resolvePreview();
}

// L’aperçu change à chaque frappe. La publication sur Discord attend la validation.
function updatePreview(name, iconUrl) {
  const appId = ($("#cAppId").value || "").trim();
  const label = ($("#cName").value || "").trim();
  const art = $("#pvArt");
  if (iconUrl !== undefined) {
    state.previewIcon = iconUrl || null;
    state.previewName = name || state.previewName;
  }
  if (state.previewIcon) {
    art.innerHTML = `<img src="${esc(state.previewIcon)}" alt="">`;
  } else {
    art.innerHTML = `<div class="pv-fallback">${appId ? esc(initials($("#cName").value || "?")) : icon("sparkles")}</div>`;
  }
  $("#pvName").textContent = label || state.previewName || t("custom.unknownApp");
  const details = ($("#cDetails").value || "").trim();
  $("#pvDetails").textContent = details || t("detail.detailsPh");
  const st = ($("#cState").value || "").trim();
  $("#pvState").textContent = st;
  $("#pvState").style.display = st ? "block" : "none";
}

// Si plusieurs recherches se chevauchent, seule la dernière peut modifier l’aperçu.
let previewSeq = 0;
async function resolvePreview() {
  const appId = ($("#cAppId").value || "").trim();
  const seq = ++previewSeq;
  state.previewIcon = null;
  state.previewName = null;
  if (!/^\d{10,}$/.test(appId)) { updatePreview(null, null); return; }
  const res = await api("resolve_app", appId);
  if (seq !== previewSeq) return;
  if (res && res.found) {
    const nameInput = $("#cName");
    if (!nameInput.value.trim() && res.name) nameInput.value = res.name;
    updatePreview(res.name, res.icon || null);
  } else {
    updatePreview(null, null);
  }
}

function bindCustomForm() {
  const form = $("#customForm");
  const ids = ["cAppId", "cName", "cDetails", "cState", "cImage", "cImageText"];
  ids.forEach((id) => {
    const el = document.getElementById(id);
    el.addEventListener("input", () => {
      updatePreview();
      if (id === "cAppId") {
        clearTimeout(state.previewTimer);
        state.previewTimer = setTimeout(resolvePreview, 600);
      }
    });
  });

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const appId = $("#cAppId").value.trim();
    if (!/^\d{10,}$/.test(appId)) { toast(t("toast.invalidId"), t("toast.invalidIdMsg"), "err"); return; }
    if (!(await ensureDiscord())) return;
    const res = await api("launch", {
      method: "rpc", appId, gameId: null,
      name: $("#cName").value.trim() || t("custom.unknownApp"),
      details: $("#cDetails").value.trim(),
      state: $("#cState").value.trim(),
      largeImage: $("#cImage").value.trim(),
      largeText: $("#cImageText").value.trim(),
      icon: null,
    });
    if (!res || !res.ok) { toast(t("toast.launchFailed"), (res && res.message) || "", "err"); return; }
    state.running = res.running;
    renderNowPlaying();
    toast(t("toast.started"), $("#cName").value.trim(), "ok");
    await refreshRecents();
  });

  $("#savePreset").onclick = async () => {
    const payload = {
      name: $("#cName").value.trim(),
      appId: $("#cAppId").value.trim(),
      details: $("#cDetails").value.trim(),
      state: $("#cState").value.trim(),
      largeImage: $("#cImage").value.trim(),
      largeText: $("#cImageText").value.trim(),
    };
    if (!payload.name) { toast(t("toast.error"), t("custom.label"), "err"); return; }
    const res = await api("save_preset", payload);
    if (!res || !res.ok) { toast(t("toast.error"), (res && res.code) || "", "err"); return; }
    state.presets = res.presets;
    state.counts.presets = state.presets.length;
    updateCounts();
    renderPresets();
    toast(t("toast.presetSaved"), payload.name, "ok");
  };
}

// Le lancement et l’enregistrement d’un preset partagent les mêmes vérifications.
// Le verrou busy empêche un double clic d’envoyer deux fois la commande.
function bindProcessForm() {
  const form = $("#processForm");
  if (!form) return;
  mountTimer("p");
  let busy = false;
  const run = async (save) => {
    if (busy) return;
    const nameInput = $("#pName");
    const exeInput = $("#pExe");
    const name = nameInput.value.trim();
    const exe = exeInput.value.trim().replace(/\\/g, "/");
    // Rust crée sa propre simulation sous ce nom, dans le dossier de la session.
    // Refuser les chemins absolus, les remontées de dossier et les noms réservés
    // par Windows. Rust refait les contrôles avant de créer le fichier.
    const parts = exe.split("/");
    const validExe = exe.length <= 240 && /^.+\.exe$/i.test(parts[parts.length - 1]) &&
      parts.every((part) => part && part !== "." && part !== ".." &&
        !/[<>:"|?*\x00-\x1f]/.test(part) && !/[. ]$/.test(part) &&
        !/^(con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])$/i.test(part.split(".")[0].trimEnd()));
    const timer = readTimer("p");
    nameInput.setCustomValidity(name ? "" : t("process.invalid"));
    exeInput.setCustomValidity(validExe ? "" : t("process.invalid"));
    if (!timer || !form.reportValidity()) return;
    const payload = { method: "process", name, exe, ...timer, visibleWindow: !!$("#pVisible").checked };
    const buttons = $$("button", form);
    busy = true;
    buttons.forEach((button) => { button.disabled = true; });
    try {
      if (!save) { await launch(payload); return; }
      const res = await api("save_preset", payload);
      if (!res || !res.ok) { toast(t("toast.saveFailed"), (res && res.message) || "", "err"); return; }
      state.presets = res.presets || [];
      state.counts.presets = state.presets.length;
      updateCounts();
      renderPresets();
      toast(t("toast.presetSaved"), payload.name, "ok");
    } finally {
      busy = false;
      buttons.forEach((button) => { button.disabled = false; });
    }
  };
  $$("input", form).forEach((input) => input.addEventListener("input", () => input.setCustomValidity("")));
  form.addEventListener("submit", (event) => { event.preventDefault(); return run(false); });
  $("#saveProcessPreset").onclick = () => run(true);
}

// Un preset mémorise les choix de lancement. À chaque utilisation, Rust calcule
// une nouvelle échéance à partir de la durée ou de l’heure de fermeture conservée.
function renderPresets() {
  const root = $("#presetGrid");
  if (!root) return;
  if (!state.presets.length) {
    root.innerHTML = `<div class="empty-inline">${t("custom.emptyPresets")}</div>`;
    return;
  }
  root.innerHTML = state.presets.map((p) => `
    <div class="preset-card" data-preset="${esc(p.id)}">
      <div class="preset-art">${p.icon ? `<img src="${esc(p.icon)}" alt="">` : icon("sparkles")}</div>
      <div style="min-width:0">
        <div class="preset-name">${esc(p.name)}</div>
        <div class="preset-sub">${esc(p.method === "process" ? [p.exe, p.stopAt ? t("timer.end", { time: p.stopAt }) : Number(p.durationMinutes) > 0 ? p.durationMinutes + " min" : ""].filter(Boolean).join(" · ") : (p.details || "App ID " + p.appId))}</div>
      </div>
      <div class="preset-actions">
        <button class="iconbtn" data-preset-play="${esc(p.id)}" title="${t("common.launch")}">${icon("play")}</button>
        <button class="iconbtn" data-preset-del="${esc(p.id)}" title="${t("common.delete")}">${icon("trash")}</button>
      </div>
    </div>`).join("");

  $$("[data-preset-play]", root).forEach((btn) => {
    btn.onclick = async () => {
      const preset = state.presets.find((p) => p.id === btn.dataset.presetPlay);
      if (!preset) return;
      if (btn.disabled) return;
      if (preset.method === "process") {
        btn.disabled = true;
        try {
          await launch({ method: "process", gameId: "preset:" + preset.id, name: preset.name,
            exe: preset.exe, durationMinutes: Number(preset.durationMinutes) || 0, stopAt: preset.stopAt,
            visibleWindow: !!preset.visibleWindow, icon: preset.icon });
        } finally { btn.disabled = false; }
        return;
      }
      if (!(await ensureDiscord())) return;
      const res = await api("launch", {
        method: "rpc", appId: preset.appId, name: preset.name,
        details: preset.details, state: preset.state,
        largeImage: preset.largeImage, largeText: preset.largeText,
        icon: preset.icon,
      });
      if (!res || !res.ok) { toast(t("toast.launchFailed"), (res && res.message) || "", "err"); return; }
      state.running = res.running;
      renderNowPlaying();
      toast(t("toast.started"), preset.name, "ok");
      await refreshRecents();
    };
  });

  $$("[data-preset-del]", root).forEach((btn) => {
    btn.onclick = async () => {
      const res = await api("delete_preset", btn.dataset.presetDel);
      if (res && res.ok) {
        state.presets = res.presets;
        state.counts.presets = state.presets.length;
        updateCounts();
        renderPresets();
        toast(t("toast.presetDeleted"), "", "ok");
      }
    };
  });
}

/* ─────────────────────────── Quêtes Discord ─────────────────────────── */
// Une seule lecture à la fois. On efface les anciens noms dès le début pour
// éviter de montrer les résultats précédents si Discord est fermé entre-temps.
let questNames = [];

async function startQuestGame(name) {
  const page = await api("search_games", name, "all", 0, 120);
  if (!Array.isArray(page?.items)) return "error";
  // La lecture des cartes a déjà remplacé les alias connus par le titre officiel.
  const game = page.items.find(g => g.name === name && g.exe && g.id);
  if (!game) return "missing";
  if (state.runningGames.some(g => String(g.gameId) === String(game.id))) return "active";
  const result = await api("launch", {
    method: "process", gameId: game.id, name: game.name, exe: game.exe,
    icon: game.icon, banner: game.banner
  });
  if (!result?.ok) return "error";
  state.running = result.running || null;
  state.runningGames = result.runningGames || state.runningGames;
  renderNowPlaying();
  return "started";
}

async function launchQuestGames() {
  const button = $("#questsLaunch");
  const refresh = $("#questsRefresh");
  if (button.disabled || refresh.disabled || !questNames.length) return;
  button.disabled = refresh.disabled = true;
  const results = [];
  const status = $("#questsStatus");
  try {
    for (const name of questNames) {
      status.textContent = t("quests.busy") + " " + (results.length + 1) + "/" + questNames.length;
      try { results.push(await startQuestGame(name)); }
      catch { results.push("error"); }
      $("#questsList").innerHTML = questNames.map((title,i) =>
        '<li><bdi>' + esc(title) + '</bdi>' + (results[i] ?
          ' · <small>' + esc(t("quests." + results[i])) + '</small>' : '') + '</li>'
      ).join("");
    }
    status.textContent = t("quests.done");
    if (results.includes("started")) await refreshRecents();
  } finally {
    button.disabled = refresh.disabled = false;
  }
}

async function loadDiscordQuests() {
  const refresh = $("#questsRefresh");
  if (refresh.disabled) return;
  const status = $("#questsStatus");
  const list = $("#questsList");
  refresh.disabled = true;
  questNames = [];
  $("#questsLaunch").disabled = true;
  status.textContent = t("quests.reading");
  list.innerHTML = "";
  try {
    const res = await api("discord_quest_snapshot");
    if (!res?.ok || !Array.isArray(res.games)) {
      if (res?.code === "discord_window_not_found") status.textContent = t("quests.discordMissing");
      else if (res?.code === "quest_window_minimized") status.textContent = t("quests.minimized");
      else if (res?.code === "quest_home_not_visible") status.textContent = t("quests.prompt");
      else status.textContent = t("quests.failed");
      return;
    }

    const games = new Set();
    for (const name of res.games) {
      if (typeof name === "string" && name.trim()) games.add(name.trim());
    }
    questNames = [...games];
    $("#questsLaunch").disabled = !games.size;
    status.textContent = t(games.size ? "quests.games" : "quests.empty");
    list.innerHTML = Array.from(games, (name) => `<li dir="auto">${esc(name)}</li>`).join("");
  } finally {
    refresh.disabled = false;
  }
}

/* ─────────────────────────── Diagnostic ─────────────────────────── */
// Le diagnostic distingue le client Discord ouvert, le canal disponible et la
// connexion active. Les détections récentes proviennent du journal local de Discord.
async function loadDiagnostics() {
  const res = await api("diagnostics");
  if (!res || !res.ok) return;
  const d = res.discord || {};
  const lib = res.library || {};
  const stats = [
    {
      label: t("diag.client"), value: d.running ? t("diag.running") : t("diag.stopped"),
      cls: d.running ? "ok" : "warn", sub: d.version ? "v" + d.version : "—",
    },
    {
      label: t("diag.ipc"), value: (res.pipes && res.pipes.length) ? res.pipes.join(" · ") : (state.settings.lang === "en" ? "None" : "Aucun"),
      cls: (res.pipes && res.pipes.length) ? "ok" : "err", sub: "discord-ipc",
    },
    {
      label: t("diag.rpc"), value: res.rpc && res.rpc.connecte ? t("diag.on") : t("diag.off"),
      cls: res.rpc && res.rpc.connecte ? "ok" : "warn", sub: (res.rpc && res.rpc.client_id) || "—",
    },
    {
      label: t("diag.catalog"), value: lib.state === "ready" ? t("diag.ready") : lib.state === "loading" ? t("diag.loading") : t("diag.error"),
      cls: lib.state === "ready" ? "ok" : lib.state === "loading" ? "warn" : "err",
      sub: fmtNum(lib.count) + (state.settings.lang === "en" ? " games" : " jeux"),
    },
  ];
  $("#statGrid").innerHTML = stats.map((s) => `
    <div class="stat">
      <div class="stat-label">${esc(s.label)}</div>
      <div class="stat-value"><span class="status-dot ${s.cls}"></span>${esc(s.value)}</div>
      <div class="stat-sub">${esc(s.sub || "")}</div>
    </div>`).join("");

  $("#diagEvents").textContent = `${res.events || 0} ${t("diag.changes")}`;
  const list = $("#detectList");
  if (res.detections && res.detections.length) {
    list.innerHTML = res.detections.slice().reverse().map((x) => `
      <div class="detect-item">
        <span class="detect-time">${esc(x.time)}</span>
        <span class="detect-game">${esc(x.game)}</span>
      </div>`).join("");
  } else {
    list.innerHTML = `<div class="detect-empty">${t("diag.noDetection")}</div>`;
  }
  $("#diagReport").textContent = res.text || "";

  $("#diagCopy").onclick = async () => {
    await copyText(res.text || "");
    toast(t("toast.copied"), "", "ok");
  };
}

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
  } catch (_) {
    const area = document.createElement("textarea");
    area.value = text;
    document.body.appendChild(area);
    area.select();
    document.execCommand("copy");
    area.remove();
  }
}

/* ─────────────────────────── Réglages ─────────────────────────── */
function applyTheme() {
  const accent = state.settings.accent || "blurple";
  document.body.className = `accent-${accent}` + (state.settings.reduced_motion ? " reduced-motion" : "");
  window.ORBS_LANG = state.settings.lang === "en" ? "en" : "fr";
  document.documentElement.lang = window.ORBS_LANG;
}

function syncSettingsUI() {
  const s = state.settings;
  updateTimerHint("p");
  $$("#langSeg button").forEach((b) => b.classList.toggle("active", b.dataset.lang === (s.lang || "fr")));
  $$("#swatches .swatch").forEach((b) => b.classList.toggle("active", b.dataset.accent === (s.accent || "blurple")));
  const set = (id, value) => { const el = document.getElementById(id); if (el) el.checked = !!value; };
  set("optMotion", s.reduced_motion);
  set("optStartup", s.start_with_windows);
  set("optAutoRefresh", s.auto_refresh);
  set("optFakeWindow", s.show_fake_window);
  const playtime = document.getElementById("optPlaytimeHours");
  if (playtime) playtime.value = String(Math.max(0, Math.min(87600, Number(s.playtime_hours) || 0)));
  const path = $("#dataPath");
  if (path && state.dataDir) path.textContent = state.dataDir;
}

// Appliquer les changements immédiatement pour que l’utilisateur voie le résultat.
// Si la sauvegarde échoue, remettre les contrôles et le thème dans l’état précédent.
async function saveSettings(patch, silent = true) {
  const previous = Object.assign({}, state.settings);
  state.settings = Object.assign({}, state.settings, patch);
  applyTheme();
  syncSettingsUI();
  const res = await api("save_settings", patch);
  if (!res || !res.ok) {
    state.settings = (res && res.settings) || previous;
    applyTheme();
    syncSettingsUI();
    toast(t("toast.saveFailed"), (res && res.message) || "", "err");
    return res;
  }
  if (res.settings) state.settings = res.settings;
  applyTheme();
  syncSettingsUI();
  if (!silent) toast(t("settings.saved"), "", "ok");
  return res;
}

// Un changement de langue agit sur les textes du HTML et sur les éléments
// construits par JavaScript, comme les lignes des simulations en cours.
function bindSettings() {
  $$("#langSeg button").forEach((btn) => {
    btn.onclick = async () => {
      await saveSettings({ lang: btn.dataset.lang });
      state._countsSig = "";
      applyI18n(document);
      refreshNav();
      updateCounts();
      renderDiscord();
      renderNowPlaying();
      renderRecents();
      renderPresets();
      syncSettingsUI();
      if (state.view === "library") fetchPage(true);
      if (state.view === "diagnostics") loadDiagnostics();
    };
  });

  $$("#swatches .swatch").forEach((btn) => {
    btn.onclick = () => saveSettings({ accent: btn.dataset.accent });
  });

  const toggles = {
    optMotion: "reduced_motion",
    optStartup: "start_with_windows",
    optAutoRefresh: "auto_refresh",
    optFakeWindow: "show_fake_window",
  };
  Object.entries(toggles).forEach(([id, key]) => {
    const el = document.getElementById(id);
    el.onchange = async () => {
      const res = await saveSettings({ [key]: el.checked }, false);
      if (id === "optStartup" && res && res.startup !== undefined) {
        state.settings.start_with_windows = res.startup;
        syncSettingsUI();
      }
    };
  });

  const playtimeInput = $("#optPlaytimeHours");
  playtimeInput.onchange = async () => {
    const requested = Number(playtimeInput.value);
    const hours = Number.isFinite(requested) ? Math.max(0, Math.min(87600, Math.floor(requested))) : 0;
    await saveSettings({ playtime_hours: hours }, false);
  };

  $("#openFolder").onclick = () => api("open_data_folder");
  $("#clearHistory").onclick = async () => {
    const res = await api("clear_history");
    if (res && res.ok) {
      state.recents = [];
      state.counts.recents = 0;
      renderRecents();
      updateCounts();
      toast(t("toast.historyCleared"), "", "ok");
    }
  };
}

/* ─────────────────────────── Boot / init ─────────────────────────── */
function setBootProgress(value, label) {
  const fill = $("#bootFill");
  if (fill) fill.style.width = `${Math.max(6, Math.min(100, value))}%`;
  if (label) $("#bootStatus").textContent = label;
}

function finishBoot() {
  setBootProgress(100);
  const boot = $("#boot");
  const shell = $("#shell");
  shell.classList.remove("hidden");
  boot.classList.add("done");
  setTimeout(() => boot.remove(), 500);
  state.ready = true;
}

// Le catalogue se charge en arrière-plan. Limiter l’attente au démarrage
// permet d’accéder aux autres fonctions même si le chargement prend du retard.
async function waitLibrary() {
  const started = Date.now();
  while (!state.ready && Date.now() - started < 30000) {
    await new Promise((r) => setTimeout(r, 350));
    const res = await api("status");
    if (!res || !res.library) continue;
    state.library = res.library;
    const pct = Math.round(8 + (res.library.progress || 0) * 88);
    setBootProgress(pct, res.library.state === "loading"
      ? `${t("library.loading")} ${res.library.progress ? Math.round(res.library.progress * 100) + "%" : ""}`
      : "");
    if (res.library.state !== "loading") {
      state.counts.games = res.library.count || 0;
      updateCounts();
      finishBoot();
      if (res.library.state === "error") {
        toast(t("error.library"), res.library.error || "", "err");
      }
      if (state.view === "library") fetchPage(true);
      return;
    }
  }
  finishBoot();
  toast(t("error.library"), t("library.loading"), "err");
}

// Récupérer les données de départ en une seule demande, puis appliquer les
// préférences avant d’afficher les premières cartes et les activités en cours.
async function boot() {
  if (state.booted) return;
  state.booted = true;

  const res = await api("bootstrap");
  if (!res || !res.ok) {
    setBootProgress(100, t("toast.noApiMsg"));
    setTimeout(() => {
      finishBoot();
      toast(t("toast.noApi"), t("toast.noApiMsg"), "err");
    }, 1200);
    return;
  }

  state.settings = res.settings || {};
  state.favorites = new Set((res.favorites || []).map(String));
  state.recents = res.recents || [];
  state.presets = res.presets || [];
  state.counts = res.counts || state.counts;
  state.discord = res.discord || state.discord;
  state.library = res.library || state.library;
  state.running = res.running || null;
  state.runningGames = res.runningGames || [];
  state.dataDir = res.dataDir || "";
  $("#versionTag").textContent = "v" + (res.version || "3.3.3");
  $("#aboutVersion").textContent = "v" + (res.version || "3.3.3");

  applyTheme();
  applyI18n(document);
  syncSettingsUI();
  renderDiscord();
  updateCounts();
  renderRecents();
  renderPresets();
  renderNowPlaying();

  if (res.library && res.library.state === "ready") {
    setBootProgress(100);
    finishBoot();
    if (state.view === "library") fetchPage(true);
  } else {
    waitLibrary();
  }
}

/* ─────────────────────────── Événements globaux ─────────────────────────── */
function bindStatic() {
  // La barre latérale et les raccourcis utilisent le même attribut data-nav.
  document.addEventListener("click", (event) => {
    const nav = event.target.closest("[data-nav]");
    if (nav) {
      event.preventDefault();
      if (nav.dataset.nav === "library" && nav.dataset.tab) go("library", nav.dataset.tab);
      else if (nav.dataset.nav === "favorites") go("favorites");
      else go(nav.dataset.nav);
      return;
    }
    const url = event.target.closest("[data-url]");
    if (url) { api("open_url", url.dataset.url); return; }
  });

  // Les boutons HTML transmettent les actions de la fenêtre Windows à Rust.
  $(".drag-zone").addEventListener("mousedown", (event) => {
    if (event.button === 0) api("window_action", event.detail === 2 ? "maximize" : "drag");
  });
  $$("[data-win]").forEach((btn) => {
    btn.onclick = async () => {
      const action = btn.dataset.win;
      if (action === "close") { await api("quit"); return; }
      const res = await api("window_action", action);
      if (action === "maximize" && res) {
        const use = btn.querySelector("use");
        if (use) use.setAttribute("href", res.maximized ? "#i-restore" : "#i-max");
      }
    };
  });

  $("#connPill").onclick = () => go("diagnostics");
  $("#discordChip").onclick = () => go("diagnostics");
  $("#searchTrigger").onclick = () => { go("library"); setTimeout(() => $("#searchInput").focus(), 120); };
  $("#addCustom").onclick = () => go("custom");
  $("#quickRefresh").onclick = refreshLibrary;
  $("#refreshBtn").onclick = refreshLibrary;

  // Une courte pause après la dernière frappe évite une recherche par caractère.
  const input = $("#searchInput");
  const field = $(".search-field");
  let debounce = null;
  input.addEventListener("input", () => {
    field.classList.toggle("has-value", !!input.value);
    clearTimeout(debounce);
    debounce = setTimeout(() => {
      state.query = input.value.trim();
      skeletonGrid(6);
      fetchPage(true);
    }, 240);
  });
  $("#searchClear").onclick = () => {
    clearTimeout(debounce);
    input.value = "";
    field.classList.remove("has-value");
    state.query = "";
    fetchPage(true);
    input.focus();
  };

  // Annuler la recherche différée avant de vider le champ du nouvel onglet.
  $$("#tabs .tab").forEach((tab) => {
    tab.onclick = () => {
      clearTimeout(debounce);
      $$("#tabs .tab").forEach((b) => b.classList.remove("active"));
      tab.classList.add("active");
      state.tab = tab.dataset.tab;
      state.query = "";
      input.value = "";
      field.classList.remove("has-value");
      skeletonGrid();
      fetchPage(true);
      refreshNav();
    };
  });

  // Charger la suite un peu avant le bas de la grille pour garder un défilement fluide.
  $("#main").addEventListener("scroll", () => {
    const el = $("#main");
    if (state.view !== "library" || !state.hasMore || state.loading) return;
    if (el.scrollTop + el.clientHeight > el.scrollHeight - 600) fetchPage(false);
  });

  bindGrid();
  bindCustomForm();
  bindProcessForm();
  bindSettings();

  $("#diagRefresh").onclick = loadDiagnostics;
  $("#questsLaunch").onclick = launchQuestGames;
  $("#questsRefresh").onclick = loadDiscordQuests;

  // Raccourcis pour fermer un dialogue, rechercher un jeu ou arrêter la présence.
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      if ($("#modalRoot").innerHTML) closeModal();
    }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      go("library");
      setTimeout(() => $("#searchInput").focus(), 120);
    }
    if ((event.ctrlKey || event.metaKey) && event.shiftKey && event.key.toLowerCase() === "s") {
      event.preventDefault();
      if (state.running) stopPresence();
    }
  });

  setInterval(tickTimer, 1000);
  setInterval(pollStatus, 1600);
}

// Après une actualisation manuelle, attendre que Rust ait fini de préparer le
// catalogue avant de remplacer les cartes déjà visibles.
async function refreshLibrary() {
  toast(t("toast.refreshing"), "", "info");
  await api("refresh_library");
  const started = Date.now();
  while (Date.now() - started < 120000) {
    await new Promise((r) => setTimeout(r, 1200));
    const res = await api("status");
    if (!res || !res.library) continue;
    state.library = res.library;
    if (res.library.state === "ready") {
      state.counts.games = res.library.count;
      updateCounts();
      toast(t("toast.refreshed"), `${fmtNum(res.library.count)} ${t("nav.library").toLowerCase()}`, "ok");
      if (state.view === "library") fetchPage(true);
      return;
    }
  }
}

// Cette vérification périodique repère aussi les arrêts survenus sans clic dans
// l’interface, par exemple la fermeture d’une petite fenêtre. Le drapeau polling
// empêche deux vérifications de se chevaucher si Rust tarde à répondre.
let polling = false;
async function pollStatus() {
  if (!state.ready || polling) return;
  polling = true;
  try {
    const res = await api("status");
    if (!res) return;
    if (res.discord) { state.discord = res.discord; renderDiscord(); }
    if (res.counts) state.counts = Object.assign(state.counts, res.counts);
    if (res.library) {
      const wasLoading = state.library.state === "loading";
      state.library = res.library;
      if (wasLoading && res.library.state !== "loading") {
        state.counts.games = res.library.count || 0;
        updateCounts();
        if (state.view === "library") fetchPage(true);
      }
    }
    const same = state.running && res.running &&
      state.running.started === res.running.started &&
      state.running.kind === res.running.kind &&
      state.running.name === res.running.name;
    const oldGames = JSON.stringify(state.runningGames);
    state.running = res.running;
    state.runningGames = res.runningGames || [];
    if (!same || oldGames !== JSON.stringify(state.runningGames)) renderNowPlaying();
    updateCounts();
  } finally {
    polling = false;
  }
}

/* ─────────────────────────── Démarrage ─────────────────────────── */
function start() {
  bindStatic();
  applyI18n(document);
  syncSettingsUI();
  setBootProgress(8, t("library.loading"));

  boot();
}

document.addEventListener("DOMContentLoaded", start);
