import { icon } from "./ui.js";
import { localize } from "./i18n.js";

const counters = {
  games: ["badgeLibrary", "tabCountAll"],
  presets: ["badgePresets"],
  favorites: ["badgeFavorites", "tabCountFav"],
  recents: ["badgeRecents", "tabCountRecent"]
};

export function shell(ctx) {
  const { $, all, api, doc, modal, number, state, t } = ctx;
  let previousBadges;

  function badges() {
    const { discord, counts, settings } = state;
    const pipe = discord.pipes?.[0];
    const online = !!discord.ipc;
    const signature = JSON.stringify([counts, settings.lang, online, pipe]);
    if (signature === previousBadges) return;
    previousBadges = signature;
    const label = t(online ? "status.online" : "status.offline");
    for (const [key, ids] of Object.entries(counters)) {
      for (const id of ids) $("#" + id).textContent = number(counts[key]);
    }
    for (const element of [$("#connPill"), $("#discordChip")]) {
      element.classList.toggle("ok", online);
      element.classList.toggle("warn", !online);
    }
    $("#connText").textContent = label;
    $("#discordChipSub").textContent = online ? [t("diag.on"), pipe].filter(Boolean).join(" · ") : t("diag.stopped");
    $("#heroPills").innerHTML = `<span class="pill ${online ? "ok" : "warn"}"><span class="dot"></span>${label}</span>
      <span class="pill">${number(counts.games)} ${t("status.games")}</span>
      <span class="pill">${icon("shield")}${t("status.local")}</span>`;
  }

  function navigation() {
    const { view, tab } = state;
    const page = view === "library" && tab !== "all" ? tab : view;
    $("#crumb").textContent = t("crumb." + page);
    for (const button of all(".nav-item[data-nav]")) {
      const current = (button.dataset.tab || button.dataset.nav) === page;
      button.classList.toggle("active", current);
      button.setAttribute("aria-current", current ? "page" : "false");
    }
    for (const section of all("[data-view]")) section.classList.toggle("active", section.dataset.view === view);
  }

  function navigate(destination, tab = "all") {
    modal.close();
    ctx.library.cancelDetails();
    const view = destination === "favorites" ? "library" : destination;
    if (destination === "favorites") tab = "favorites";
    const changed = view !== state.view || tab !== state.tab;
    if (view !== "library" && state.settings.eco && state.view === "library") ctx.library.release();
    state.view = view;
    state.tab = tab;
    navigation();
    $("#main").scrollTop = 0;
    switch (view) {
      case "library": if (changed) return ctx.library.openTab(); break;
      case "quests": return ctx.readQuests();
      case "diagnostics": return ctx.inspect();
      case "settings": return ctx.settings.render();
      case "custom":
        ctx.custom.preview();
        ctx.custom.refreshTimer();
        ctx.custom.renderPresets();
    }
  }

  function refreshLocale() {
    localize(doc, t);
    ctx.updateLabels?.();
    badges();
    navigation();
    ctx.activity.render();
    ctx.library.recents();
    ctx.custom.renderPresets();
    ctx.custom.refreshTimer();
    ctx.custom.preview();
  }

  async function changeWindow(action) {
    if (action === "close") return api("quit");
    const result = await api("window_action", action);
    if (result.ok && action === "maximize") {
      $('[data-win="maximize"] use').setAttribute("href", result.maximized ? "#i-restore" : "#i-max");
    }
  }

  function search() {
    navigate("library");
    $("#searchInput").focus();
  }

  function bindNavigation() {
    for (const dir of ["n","ne","e","se","s","sw","w","nw"]) {
      const area = doc.createElement?.("div");
      if (!area) continue;
      area.className = "edge edge-" + dir;
      area.style.cursor = dir + "-resize";
      area.onmousedown = e => { if (!e.button) { e.preventDefault(); changeWindow("size-"+dir); } };
      doc.body.appendChild?.(area);
    }
    for (const button of all("[data-nav]")) {
      const { nav, tab } = button.dataset;
      button.onclick = () => navigate(nav, tab);
    }
    for (const link of all("[data-url]")) link.onclick = () => api("open_url", link.dataset.url);
    for (const button of all("[data-win]")) button.onclick = () => changeWindow(button.dataset.win);
    $(".drag-zone").onmousedown = event => {
      if (event.button === 0) changeWindow(event.detail === 2 ? "maximize" : "drag");
    };
    $("#connPill").onclick = $("#discordChip").onclick = () => navigate("diagnostics");
    $("#addCustom").onclick = () => navigate("custom");
    $("#searchTrigger").onclick = search;
    $("#diagRefresh").onclick = ctx.inspect;
    $("#questsRefresh").onclick = ctx.readQuests;

    doc.addEventListener("keydown", event => {
      if (event.key === "Escape") modal.close();
      if (!event.ctrlKey && !event.metaKey) return;
      const key = event.key.toLowerCase();
      if (key === "k") {
        event.preventDefault();
        search();
      } else if (key === "s" && event.shiftKey) {
        event.preventDefault();
        if (state.running?.kind === "rpc") ctx.activity.stopPresence();
      }
    });
  }

  return { badges, navigate, refreshLocale, bindNavigation };
}
