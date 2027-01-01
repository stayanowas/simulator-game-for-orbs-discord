import { e, guard, hue, icon, initials, picture } from "./ui.js";
import { schedule } from "./schedule.js";

const PAGE_SIZE = 60;
const skeleton = size => '<div class="skeleton"></div>'.repeat(size);

function card(game, favorite, active, t) {
  const name = e(game.name);
  const id = e(game.id);
  const portrait = game.steam && game.portrait;
  const detail = game.steam ? "Steam · " + game.steam : "App ID · " + String(game.id).slice(-6);
  const action = t(active ? "common.stop" : "common.launch");
  return `<article class="game-card" data-id="${id}" tabindex="0" aria-label="${name}">
    <div class="card-cover${portrait ? "" : " card-cover--icon"}" style="--hue:${hue(game.name)}">
      <div class="cover-fb"${!portrait && !game.icon ? ' style="display:grid"' : ""}>
        <span class="card-init">${e(initials(game.name))}</span>
      </div>
      ${portrait ? `<img loading="lazy" decoding="async" class="art" src="${e(portrait)}" alt="">` : ""}
      ${game.icon ? `<img loading="lazy" decoding="async" class="icon" src="${e(game.icon)}" alt=""${portrait ? ' style="display:none"' : ""}>` : ""}
      <div class="card-veil"></div>
      <button class="card-fav${favorite ? " is-fav" : ""}" data-fav="${id}" aria-pressed="${favorite}"
        title="${t("detail.fav")}">${icon("star")}</button>
      <button class="card-play${active ? " is-running" : ""}" data-play="${id}" title="${action}">
        ${icon(active ? "stop" : "play")}
      </button>
      ${game.exe ? `<span class="card-exe">${e(game.exe)}</span>` : `<button type="button" class="card-exe none" data-lookup="${id}" title="${e(t("v5.steam"))}">${e(t("card.noExe"))} · Steam ↗</button>`}
    </div>
    <div class="card-info"><div class="card-name">${name}</div><div class="card-sub">${e(detail)}</div></div>
  </article>`;
}

function presence(game, details = "", state = "") {
  const { id, name, icon, banner } = game;
  return { method: "rpc", gameId: id, appId: id, name, icon, banner, details, state };
}

function session(game, timer) {
  const { id, name, icon, banner, exe } = game;
  return { method: "process", gameId: id, name, icon, banner, exe, ...timer };
}

export function library(ctx) {
  const { $, all, api, host, modal, state, t, toast } = ctx;
  let revision = 0;
  let pendingQuery;
  let openRequest = 0;
  let recentRequest = 0;
  const grid = $("#grid");
  const input = $("#searchInput");
  const sameId = (a, b) => String(a) === String(b);
  const byId = id => state.items.find(entry => sameId(entry.id, id));
  const isLive = game => state.running?.kind === "rpc" && sameId(state.running.gameId, game.id);

  function syncButtons() {
    // Index local pour synchroniser la grille en un seul passage.
    const active = state.running?.kind === "rpc" ? String(state.running.gameId) : null;
    const available = active && !byId(active)?.exe;
    for (const button of all("[data-play]")) {
      const stop = !!available && button.dataset.play === active;
      const title = t(stop ? "common.stop" : "common.launch");
      if (button.title === title && button.classList.contains("is-running") === stop) continue;
      button.title = title;
      button.classList.toggle("is-running", stop);
      button.innerHTML = icon(stop ? "stop" : "play");
    }
  }

  function suggest(item = null, dialog = null) {
    const target = $(item ? "#detailSteam" : "#storeSearch");
    const query = item?.name || state.query;
    target.replaceChildren?.();
    if (!item && (state.tab !== "all" || !query)) return;
    const token = revision;
    function choice(title, callback) {
      const button = ctx.doc.createElement("button");
      button.className = "btn btn--ghost";
      button.textContent = title;
      button.onclick = callback;
      target.append(button);
    }
    function fill(name, exe, id) {
      const source = $("#steamSource");
      source.classList.toggle("hidden",!id);
      source.onclick = () => api("open_url","https://steamdb.info/app/"+id+"/config/");
      $("#pName").oninput = () => source.classList.add("hidden");
      ctx.navigate("custom");
      $("#pName").value = name;
      $("#pExe").value = exe;
      $("#pExe").setCustomValidity("");
      $("#pExe").focus();
    }
    async function find(game) {
      target.textContent = t("library.loading");
      const reply = await api("steam", game ? {id:game.id} : {query});
      if (dialog ? modal.current !== dialog : token !== revision || state.view !== "library") return;
      const candidates = reply.items || [];
      target.textContent = !reply.ok ? t("v5.unavailable") : !candidates.length ? t("library.emptyTitle") : "";
      if (game && candidates.length === 1) return fill(game.name,candidates[0],game.id);
      for (const result of candidates) {
        if (game) choice(result, () => fill(game.name,result,game.id));
        else choice(result.name + " · " + result.id, () => find(result));
      }
      if (game) choice("SteamDB ↗", () => api("open_url","https://steamdb.info/app/"+game.id+"/config/"));
      if (!candidates.length || game) actions();
    }
    function actions() {
      choice(t("v5.steam"), () => find());
      choice(t("process.title"), () => fill(query,""));
    }
    if (!item) return actions();
    const id = Number(item.steam);
    return find(Number.isSafeInteger(id) && id > 0 ? {id, name:item.name} : null);
  }

  function emptyMessage() {
    if ($("#storeSearch")?.append) suggest();
    const defaults = { favorites: "empty.favorites", recents: "empty.recent" };
    const title = defaults[state.tab] ?? (state.query ? "library.emptyTitle" : "empty.library");
    $("#gridEmpty h3").textContent = t(title);
    $("#gridEmpty p").textContent = state.tab === "all" && state.query ? t("library.emptySub") : "";
  }

  // Une page suivante attend la précédente. Une nouvelle saisie, elle, invalide
  // immédiatement les réponses des anciennes recherches, même pendant le délai.
  async function fetchPage(reset) {
    if (!reset && (state.loading || !state.hasMore)) return;
    const request = ++revision;
    const offset = reset ? 0 : state.items.length;
    state.loading = true;
    const response = await api("search_games", state.query, state.tab, offset, state.settings.eco ? 24 : PAGE_SIZE);
    if (request !== revision) return;
    state.loading = false;
    const entries = Array.isArray(response.items) ? response.items : [];
    state.hasMore = entries.length > 0 && !!response.hasMore;
    const markup = entries.map(game => card(state.settings.eco ? {...game, portrait:null,icon:null} : game, state.favorites.has(String(game.id)),
      !game.exe && isLive(game), t)).join("");
    if (reset) {
      state.items = entries;
      grid.innerHTML = markup;
    } else {
      state.items.push(...entries);
      grid.insertAdjacentHTML("beforeend", markup);
    }
    const waiting = !state.items.length && state.library.state === "loading";
    if (waiting) grid.innerHTML = skeleton(12);
    if (!state.items.length && !waiting) emptyMessage();
    $("#gridEmpty").classList.toggle("hidden", waiting || !!state.items.length);
    $("#loadMore").classList.toggle("hidden", !state.hasMore);
  }

  function search(defer = false) {
    host.clearTimeout(pendingQuery);
    revision++;
    state.query = input.value.trim();
    state.hasMore = false;
    state.items = [];
    $(".search-field").classList.toggle("has-value", !!input.value);
    grid.innerHTML = skeleton(defer ? 6 : 12);
    $("#gridEmpty").classList.add("hidden");
    $("#loadMore").classList.add("hidden");
    if (defer) pendingQuery = host.setTimeout(() => fetchPage(true), 240);
    else return fetchPage(true);
  }

  function openTab() {
    input.value = "";
    for (const tab of all("#tabs .tab")) tab.classList.toggle("active", tab.dataset.tab === state.tab);
    return search();
  }

  async function favorite(id) {
    const result = await api("toggle_favorite", String(id));
    if (!result.ok) return toast(t("toast.saveFailed"), result.message, "err");
    const selected = !!result.fav;
    if (selected) state.favorites.add(String(id));
    else state.favorites.delete(String(id));
    state.counts.favorites = state.favorites.size;
    for (const star of all("[data-fav]")) {
      if (!sameId(star.dataset.fav, id)) continue;
      star.classList.toggle("is-fav", selected);
      star.setAttribute("aria-pressed", String(selected));
    }
    ctx.badges();
    if (state.view === "library" && state.tab === "favorites") fetchPage(true);
    toast(t(selected ? "toast.fav" : "toast.unfav"));
  }

  function showDetails(game, lookup = false) {
    const art = !state.settings.eco && game.steam && game.banner;
    const id = e(game.id);
    const starred = state.favorites.has(String(game.id));
    const live = isLive(game);
    const field = (key, name) => `<label class="field"><span class="field-label">${t("custom." + key)}</span>
      <input id="${name}" maxlength="128" placeholder="${e(t("detail." + key + "Ph"))}"></label>`;
    const dialog = modal.show(`<div class="modal" role="dialog" aria-modal="true" aria-labelledby="detailTitle">
      <button class="modal-close" aria-label="${t("common.close")}">${icon("close")}</button>
      <div class="detail-hero${art ? "" : " no-art"}">
        <div class="detail-id">
          <div class="detail-icon">${!state.settings.eco && game.icon ? picture(game.icon) : `<span class="card-init" style="--hue:${hue(game.name)}">${e(initials(game.name))}</span>`}</div>
          <div class="detail-titles">
            <div class="detail-name" id="detailTitle">${e(game.name)}</div>
            <div class="detail-badges">
              <span class="chip accent">${t("detail.rpc")}</span><span class="chip">${id}</span>
              ${game.steam ? `<span class="chip">Steam ${e(game.steam)}</span>` : ""}
            </div>
          </div>
        </div>
      </div>
      <div class="detail-body">
        <div class="form-row">${field("details", "mDetails")}${field("state", "mState")}</div>
        ${game.exe ? `<div id="mSchedule"></div>
          <label class="process-check"><input id="mVisible" type="checkbox">
          <span>${t("process.visible")}</span></label>` : ""}
        <div class="detail-actions">
          ${game.exe ? `<button class="btn btn--primary" id="mLaunch">${icon("cpu")}<span>${t("process.launch")}</span></button>` : ""}
          <button class="btn btn--${game.exe ? "ghost" : "primary"}" id="mPresence">
            ${icon(live ? "stop" : "play")}<span>${t(live ? "common.stop" : "detail.launch")}</span>
          </button>
          <button class="iconbtn${starred ? " is-fav" : ""}" id="mFav" data-fav="${id}" title="${t("detail.fav")}" aria-pressed="${starred}">${icon("star")}</button>
        </div>
        ${game.exe ? "" : `<div id="detailSteam" aria-live="polite"><button type="button" class="btn btn--ghost" id="steamFind">${icon("search")} ${t("v5.steam")}</button></div>`}
        <p class="detail-hint">${game.exe ? `${t("detail.exe")} · <b>${e(game.exe)}</b> — ${t("detail.hint")}`
          : t(game.sessionOnly ? "detail.presence" : "detail.noExe")}</p>
      </div>
    </div>`);
    // Affecter la propriété CSS séparément empêche toute insertion de style
    // ou d’attribut via l’adresse d’une image.
    if (art) $(".detail-hero").style.backgroundImage = `url(${JSON.stringify(art)})`;
    $("#mDetails").value = game.details || "";
    $("#mFav").onclick = guard(() => [$("#mFav")], () => favorite(game.id));
    const action = guard(() => all(".detail-actions button"), type => {
      if (type === "process") {
        const timer = dialog.timer.read();
        if (timer) return ctx.activity.launch(session(game, { ...timer, visibleWindow: $("#mVisible").checked }));
      } else if (live) {
        if (isLive(game)) return ctx.activity.stopPresence();
        modal.close(dialog);
      } else {
        return ctx.activity.launch(presence(game, $("#mDetails").value.trim(), $("#mState").value.trim()));
      }
    });
    if (game.exe) {
      $("#mVisible").checked = state.settings.show_fake_window !== false;
      dialog.timer = schedule(ctx, "m");
      $("#mLaunch").onclick = () => action("process");
    }
    $("#mPresence").onclick = () => action("rpc");
    if (!game.exe) {
      $("#steamFind").onclick = () => suggest(game, dialog);
      if (lookup) return suggest(game, dialog);
    }
  }

  async function details(item, recent = false) {
    if (!item) return;
    const request = ++openRequest;
    if (item.method === "process") {
      // L’historique décrit la dernière fenêtre, pas la préférence actuelle.
      return ctx.custom.edit({ ...item, visibleWindow: state.settings.show_fake_window !== false });
    }
    if (recent && item.appId) return ctx.custom.edit(item);
    const result = await api("get_game", item.id);
    if (request !== openRequest) return;
    if (result.ok) showDetails(result);
    else if (recent) ctx.custom.edit(item);
    else toast(t("toast.error"), result.message, "err");
  }

  function quickLaunch(id) {
    const game = byId(id);
    if (!game) return;
    if (!game.exe) return isLive(game) ? ctx.activity.stopPresence() : ctx.activity.launch(presence(game));
    // Une activité récente mémorise le minuteur. La flèche de lancement
    // respecte le réglage actuel, même après un lancement sans fenêtre.
    const options = { visibleWindow: state.settings.show_fake_window !== false };
    if (game.method === "process") {
      options.durationMinutes = Number(game.durationMinutes) || 0;
      options.stopAt = game.stopAt;
    }
    return ctx.activity.launch(session(game, options));
  }

  function recents() {
    const row = $("#recentRow");
    row.innerHTML = state.recents.slice(0, 12).map(game => `<div class="recent-card" role="button"
        tabindex="0" data-recent="${e(game.id)}">
      <div class="recent-art">${picture(!state.settings.eco && (game.icon || game.banner))}</div>
      <div style="min-width:0"><div class="recent-name">${e(game.name)}</div>
        <div class="recent-sub">${e(game.exe || "App ID " + String(game.id).slice(-6))}</div></div>
    </div>`).join("") || `<div class="empty-inline">${t("empty.recent")}</div>`;
    for (const button of all("[data-recent]", row)) {
      button.onclick = () => details(state.recents.find(game => sameId(game.id, button.dataset.recent)), true);
      button.onkeydown = event => {
        if (["Enter", " "].includes(event.key)) {
          event.preventDefault();
          button.click();
        }
      };
    }
  }

  function setRecents(items) {
    recentRequest++;
    state.recents = items;
    state.counts.recents = items.length;
    recents();
    ctx.badges();
    if (state.view === "library" && state.tab === "recents") fetchPage(true);
  }

  async function refreshRecents() {
    const request = ++recentRequest;
    const result = await api("bootstrap");
    if (request === recentRequest && Array.isArray(result.recents)) setRecents(result.recents);
  }

  function bind() {
    input.oninput = () => search(true);
    $("#searchClear").onclick = () => {
      input.value = "";
      search();
      input.focus();
    };
    for (const tab of all("#tabs .tab")) tab.onclick = () => ctx.navigate("library", tab.dataset.tab);
    const main = $("#main");
    main.addEventListener("scroll", () => {
      if (state.view === "library" && main.scrollHeight - main.clientHeight - main.scrollTop < 600) fetchPage(false);
    }, { passive: true });

    grid.onclick = event => {
      const button = event.target.closest("button");
      if (!button) return details(byId(event.target.closest("[data-id]")?.dataset.id));
      if (button.disabled) return;
      if (button.dataset.lookup) {
        const game = byId(button.dataset.lookup);
        if (game) { ++openRequest; return showDetails(game, true); }
        return;
      }
      const task = button.dataset.fav ? () => favorite(button.dataset.fav) : () => quickLaunch(button.dataset.play);
      return guard(() => [button], task)();
    };
    grid.onkeydown = event => {
      if (event.target.dataset.id && ["Enter", " "].includes(event.key)) {
        event.preventDefault();
        details(byId(event.target.dataset.id));
      }
    };
  }

  return { bind, syncButtons, recents, setRecents, refreshRecents, quickLaunch, showDetails,
    release() { ++revision; host.clearTimeout(pendingQuery); state.items = []; state.loading = false; grid.innerHTML = ""; },
    fetchPage, openTab, cancelDetails() { openRequest++; } };
}
