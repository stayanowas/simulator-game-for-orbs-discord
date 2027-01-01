// Point d’entrée WebView2. Les modules partagent un état par fenêtre et
// reçoivent leurs dépendances au démarrage. Aucun accès direct au disque.
import { updates } from "./updates.js";
import { connect } from "./bridge.js";
import { translate } from "./i18n.js";
import { guard, imageFailure, uiTools } from "./ui.js";
import { activities } from "./activities.js";
import { custom } from "./custom.js";
import { diagnostics, questList } from "./inspect.js";
import { library } from "./library.js";
import { settings } from "./settings.js";
import { shell } from "./shell.js";
import { mountWallpaper } from "./wallpaper.js";

function initialState() {
  return {
    settings: {}, counts: {}, favorites: new Set(), recents: [], presets: [], dataDir: "",
    discord: {}, library: { state: "loading" }, running: null, runningGames: [],
    view: "home", tab: "all", query: "", items: [], hasMore: false, loading: false, ready: false
  };
}

export function createApp(doc, host, api, translator = translate) {
  const state = initialState();
  const t = (key, vars) => translator(state.settings.lang || "fr", key, vars);
  const number = value => Number(value || 0).toLocaleString(state.settings.lang || "fr");
  const ctx = { ...uiTools(doc, host), api, state, t, number };
  const { $, toast } = ctx;
  Object.assign(ctx, shell(ctx));
  ctx.library = library(ctx);
  ctx.custom = custom(ctx);
  ctx.activity = activities(ctx);
  ctx.settings = settings(ctx);
  ctx.readQuests = questList(ctx, () => api("discord_quest_snapshot"));
  ctx.inspect = diagnostics(ctx);

  // Le démarrage et le rechargement utilisent le même suivi de catalogue.
  // Une seule requête d’état peut être en cours. Les intervalles ne s’empilent
  // pas si le client met plusieurs secondes à répondre.
  let polling;
  let refreshing = false;
  function applyStatus(result) {
    if (result.discord) state.discord = result.discord;
    if (result.counts) Object.assign(state.counts, result.counts);
    const wasLoading = state.library.state === "loading";
    if (result.library) {
      state.library = result.library;
      state.counts.games = state.library.count || 0;
    }
    ctx.badges();
    ctx.activity.apply(result);
    if (state.ready && wasLoading && state.library.state !== "loading" && !refreshing) {
      if (state.view === "library") ctx.library.fetchPage(true);
      if (state.library.state === "error") toast(t("error.library"), state.library.error, "err");
    }
  }

  function poll() {
    if (!polling) {
      polling = api("status").then(applyStatus).finally(() => { polling = null; });
    }
    return polling;
  }

  const delay = ms => new Promise(resolve => host.setTimeout(resolve, ms));
  function progress() {
    const fraction = Math.max(0, Math.min(1, Number(state.library.progress) || 0));
    $("#bootFill").style.width = (8 + 88 * fraction) + "%";
    $("#bootStatus").textContent = t("library.loading") + (fraction ? " " + Math.round(fraction * 100) + "%" : "");
  }

  const refresh = guard(() => [$("#quickRefresh"), $("#refreshBtn")], async () => {
    refreshing = true;
    try {
      toast(t("toast.refreshing"), "", "info");
      const response = await api("refresh_library");
      if (response.ok === false) return toast(t("error.library"), response.message, "err");
      if (polling) await polling;
      const until = Date.now() + 120_000;
      do {
        await delay(1100);
        await poll();
        if (state.library.state !== "loading") break;
      } while (Date.now() < until);
      if (state.library.state === "ready") {
        toast(t("toast.refreshed"), number(state.library.count) + " " + t("status.games"));
        if (state.view === "library") ctx.library.fetchPage(true);
      } else toast(t("error.library"), state.library.error || t("library.loading"), "err");
    } finally {
      refreshing = false;
    }
  });

  async function boot() {
    progress();
    const response = await api("bootstrap");
    if (response.ok) {
      state.settings = response.settings || {};
      if (typeof response.startup === "boolean") state.settings.start_with_windows = response.startup;
      state.favorites = new Set((response.favorites || []).map(String));
      state.recents = response.recents || [];
      state.presets = response.presets || [];
      state.dataDir = response.dataDir || "";
      if (response.version) {
        $("#versionTag").textContent = $("#aboutVersion").textContent = "v" + response.version.replace(/\.0\.0$/, "");
      }
      applyStatus(response);
      ctx.settings.render();
      ctx.refreshLocale();
      // Ouvrir les autres onglets rapidement même si le réseau est lent.
      const until = Date.now() + 3000;
      while (state.library.state === "loading" && Date.now() < until) {
        progress();
        await delay(300);
        await poll();
      }
      if (state.library.state === "error") toast(t("error.library"), state.library.error, "err");
    } else toast(t("toast.noApi"), t("toast.noApiMsg"), "err");

    $("#bootFill").style.width = "100%";
    $("#shell").classList.remove("hidden");
    const splash = $("#boot");
    splash.classList.add("done");
    host.setTimeout(() => splash.remove(), 500);
    state.ready = true;
    return !!response.ok;
  }

  async function start() {
    ctx.bindNavigation();
    ctx.library.bind();
    ctx.settings.bind();
    ctx.custom.bind();
    $("#quickRefresh").onclick = $("#refreshBtn").onclick = refresh;
    if (!await boot()) return;
    mountWallpaper(ctx);
    updates(ctx);
    let statusJob, clockJob;
    ctx.heartbeat = () => {
      host.clearInterval?.(statusJob);
      host.clearInterval?.(clockJob);
      const eco = state.settings.eco;
      if (eco && doc.hidden) return;
      statusJob = host.setInterval(poll, eco ? 12000 : 1600);
      clockJob = host.setInterval(() => {
        if (!eco || state.running || state.runningGames.length || state.view === "custom") ctx.activity.tick();
      }, 1000);
    };
    doc.addEventListener("visibilitychange", () => {
      if (!state.settings.eco) return;
      ctx.heartbeat();
      if (!doc.hidden) poll();
    });
    ctx.heartbeat();
  }

  return { ...ctx, boot, start, poll };
}

if (typeof window !== "undefined" && typeof document !== "undefined") {
  const api = connect(window);
  window.addEventListener("error", event => {
    if (event.target instanceof HTMLImageElement) imageFailure(event.target);
    else if (event.message) api("debug_log", String(event.message));
  }, true);
  window.addEventListener("unhandledrejection", event => api("debug_log", String(event.reason)));
  // Le script est chargé avec type="module", une fois le HTML analysé.
  createApp(document, window, api).start();
}
