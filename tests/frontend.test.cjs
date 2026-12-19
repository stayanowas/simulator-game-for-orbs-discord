// Lancer ces tests depuis la racine du projet avec node --test tests/frontend.test.cjs.
// Node exécute le JavaScript de l’application avec des réponses simulées.
// Les tests de l’interface peuvent ainsi tourner sans ouvrir Orbs ni Discord.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const source = fs.readFileSync(path.join(__dirname, "..", "web", "js", "app.js"), "utf8");

test("timer labels and stop times render in both languages", () => {
  const source = fs.readFileSync(path.join(__dirname, "..", "web", "js", "i18n.js"), "utf8");
  const context = { window: { ORBS_LANG: "fr" } };
  vm.runInNewContext(source, context);
  assert.equal(context.t("timer.button"), "Minuteur");
  assert.equal(context.t("timer.tomorrow", { time: "00:05" }), "Demain à 00:05");
  context.window.ORBS_LANG = "en";
  assert.equal(context.t("timer.button"), "Timer");
  assert.equal(context.t("timer.today", { time: "21:45" }), "Today at 21:45");
});

test("the WebView bridge matches out-of-order replies and discards late results", async () => {
  const messages = [];
  const window = { ipc: { postMessage: (json) => messages.push(JSON.parse(json)) } };
  const timers = new Set();
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "..", "web", "js", "bridge.js"), "utf8"), {
    window,
    setTimeout(fn) { timers.add(fn); return fn; },
    clearTimeout(fn) { timers.delete(fn); },
  });
  const game = window.orbs.call("get_game", "1234");
  const status = window.orbs.call("status");
  assert.deepEqual(messages[0].args, ["1234"]);
  window.orbs.reply(messages[1].id, { ok: true });
  window.orbs.reply(messages[0].id, { name: "Test" });
  assert.equal((await game).name, "Test");
  assert.equal((await status).ok, true);
  assert.equal(timers.size, 0);
  const delayed = window.orbs.call("status");
  for (const timeout of timers) timeout();
  window.orbs.reply(messages[2].id, { ok: true });
  assert.equal((await delayed).code, "timeout");
});

// Reproduit les propriétés HTML utilisées par les tests. On peut ainsi vérifier
// le texte affiché, l’état d’un bouton ou la réaction à un clic.
function element(dataset = {}) {
  const classes = new Set();
  const queries = new Map();
  const listeners = new Map();
  return {
    dataset, innerHTML: "", textContent: "", value: "", style: {},
    queries, listeners, children: [], disabled: false, validityMessage: "",
    classList: {
      add(...names) { names.forEach((name) => classes.add(name)); },
      remove(...names) { names.forEach((name) => classes.delete(name)); },
      contains(name) { return classes.has(name); },
      toggle(name, force) {
        const enabled = force === undefined ? !classes.has(name) : !!force;
        if (enabled) classes.add(name); else classes.delete(name);
        return enabled;
      },
    },
    addEventListener(name, callback) { listeners.set(name, callback); },
    setAttribute(name, value) { this[name] = value; },
    select() {},
    querySelectorAll(selector) { return queries.get(selector) || []; },
    insertAdjacentHTML(_position, html) { this.innerHTML += html; },
    appendChild(child) { this.children.push(child); },
    setCustomValidity(message) { this.validityMessage = message; },
    reportValidity() { return !this.validityMessage; },
    focus() { this.focused = true; },
    remove() {},
  };
}

// Chaque test dispose de ses propres éléments et choisit les réponses de l’API.
// Le contexte isolé évite qu’un favori ou un minuteur persiste entre deux tests.
function harness({ buttons = [], api = {} } = {}) {
  const nodes = new Map();
  const getNode = (selector) => {
    if (!nodes.has(selector)) nodes.set(selector, element());
    return nodes.get(selector);
  };
  const document = {
    addEventListener() {},
    querySelector(selector) {
      if (selector === "[data-play]") return buttons[0] || null;
      return getNode(selector);
    },
    querySelectorAll(selector) {
      if (selector === "[data-play]") return buttons;
      return getNode(selector).querySelectorAll(selector);
    },
    getElementById(id) { return getNode("#" + id); },
    createElement() { return element(); },
    body: element(), documentElement: {},
  };
  const context = vm.createContext({
    document,
    window: {
      addEventListener() {}, orbs: { call: (method, ...args) => api[method](...args) },
      screen: { availWidth: 1280, availHeight: 900 }, devicePixelRatio: 1,
    },
    setTimeout() { return 1; }, clearTimeout() {},
    t(key, vars) { return vars && "count" in vars ? key + ":" + vars.count : key; }, applyI18n() {},
  });
  vm.runInContext(source + "\n;globalThis.app = { state, boot, renderNowPlaying, fetchPage, bindProcessForm, renderPresets, renderRecents, openCustomWith, quickLaunch, stopAllProcesses, saveSettings, tickTimer, openTimer, openGame, loadDiscordQuests, launchQuestGames };", context);
  return { ...context.app, nodes, getNode };
}

// La vue Quêtes reçoit uniquement du texte. Une actualisation ne doit jamais
// appeler les commandes qui changent l’activité ou démarrent un processus.
test("Discord Quests displays unique game names as text and never launches anything", async () => {
  const calls = [];
  const app = harness({ api: new Proxy({}, {
    get(_target, method) {
      return () => {
        calls.push(method);
        return { ok: true, games: ["Roblox", " Roblox ", "ARK: Survival Ascended", null, " ", "Test <a> & Cie"] };
      };
    },
  }) });
  app.state.view = "quests";
  await app.loadDiscordQuests();
  assert.deepEqual(calls, ["discord_quest_snapshot"]);
  const list = app.getNode("#questsList");
  assert.equal(list.innerHTML,
    '<li dir="auto">Roblox</li><li dir="auto">ARK: Survival Ascended</li><li dir="auto">Test &lt;a&gt; &amp; Cie</li>');
  assert.equal(list.listeners.size, 0);
  assert.equal(list.onclick, undefined);
  assert.equal(app.getNode("#questsStatus").textContent, "quests.games");
  assert.equal(app.getNode("#questsRefresh").disabled, false);
  assert.equal(app.state.runningGames.length, 0);
});

test("refreshing Discord Quests serialises reads and clears previous names even on error", async () => {
  const reads = [];
  const app = harness({ api: {
    discord_quest_snapshot() { return new Promise(resolve => reads.push(resolve)); },
  } });
  const refresh = app.getNode("#questsRefresh");
  const status = app.getNode("#questsStatus");
  const list = app.getNode("#questsList");
  for (const [result, message] of [
    [{ ok: true, games: [] }, "quests.empty"],
    [{ ok: false, code: "discord_window_not_found" }, "quests.discordMissing"],
    [{ ok: false, code: "quest_window_minimized" }, "quests.minimized"],
    [{ ok: false, code: "quest_home_not_visible" }, "quests.prompt"],
    [{ ok: false, code: "uia_timeout" }, "quests.failed"],
    [{ ok: true, quests: [{ title: "Not a game" }] }, "quests.failed"],
  ]) {
    list.innerHTML = "Old game";
    const pending = app.loadDiscordQuests();
    assert.equal(status.textContent, "quests.reading");
    assert.equal(refresh.disabled, true);
    assert.equal(list.innerHTML, "");
    await app.loadDiscordQuests();
    assert.equal(reads.length, 1);
    reads.shift()(result);
    await pending;
    assert.equal(status.textContent, message);
    assert.equal(list.innerHTML, "");
    assert.equal(refresh.disabled, false);
  }
});

// Le test décide quand chaque recherche se termine. Il peut donc reproduire
// l’arrivée tardive d’un résultat après une nouvelle saisie, sans attendre.
function searchHarness() {
  const requests = [];
  const app = harness({ api: {
    search_games(...args) {
      return new Promise((resolve) => requests.push({ args, resolve }));
    },
  } });
  app.state.library.state = "ready";
  return { ...app, requests };
}

function game(id) { return { id, name: "Game " + id }; }
function ids(app) { return Array.from(app.state.items, (item) => item.id); }

test("bootstrap finishes when the library contains no play buttons", async () => {
  const app = harness({ api: {
    bootstrap: async () => ({ ok: true, settings: {}, library: { state: "ready", count: 0 } }),
    fit_window: async () => ({ ok: true }),
  } });
  await app.boot();
  assert.equal(app.state.ready, true);
  assert.equal(app.getNode("#boot").classList.contains("done"), true);
  assert.equal(app.getNode("#nowPlaying").innerHTML, "");
});

test("now-playing updates every play button", () => {
  const buttons = [element({ play: "one" }), element({ play: "two" })];
  const app = harness({ buttons });
  app.state.items = [game("one"), game("two")];
  app.state.running = { gameId: "two", kind: "rpc", name: "Game two", started: 1 };
  app.renderNowPlaying();
  assert.equal(buttons[0].classList.contains("is-running"), false);
  assert.equal(buttons[0].title, "common.launch");
  assert.equal(buttons[1].classList.contains("is-running"), true);
  assert.equal(buttons[1].title, "common.stop");
});

test("the library play button launches an additional instance of the same game", async () => {
  const first = { gameId: "one", instanceId: "first", kind: "process", name: "Game one", started: 1 };
  const second = { ...first, instanceId: "second" };
  const runningGames = [first, second];
  const calls = [];
  const play = element({ play: "one" });
  const stop = element({ stopGame: "first" });
  const app = harness({ buttons: [play], api: {
    launch(payload) { calls.push(payload); return { ok: true, code: "process_started", runningGames }; },
    status() { return { runningGames }; },
    stop_game(id) { calls.push(id); return { ok: true, runningGames: [second] }; },
  } });
  app.state.items = [{ ...game("one"), exe: "game.exe" }];
  app.state.runningGames = [first];
  app.getNode("#nowPlaying").queries.set("[data-stop-game]", [stop]);
  app.renderNowPlaying();
  assert.equal(play.title, "common.launch");
  await app.quickLaunch("one");
  assert.equal(calls[0].method, "process");
  assert.equal(calls[0].gameId, "one");
  assert.match(app.getNode("#nowPlaying").innerHTML, /data-stop-game="first"[\s\S]+data-stop-game="second"/);
  await stop.onclick();
  assert.equal(calls[1], "first");
  assert.equal(app.state.runningGames[0].instanceId, "second");
});

test("a new query starts immediately and its results survive an older late response", async () => {
  const app = searchHarness();
  app.state.query = "old";
  const old = app.fetchPage(true);
  app.state.query = "new";
  const current = app.fetchPage(true);
  assert.equal(app.requests.length, 2);
  assert.deepEqual(app.requests.map((request) => request.args[0]), ["old", "new"]);
  app.requests[1].resolve({ items: [game("new")], hasMore: false });
  await current;
  app.requests[0].resolve({ items: [game("old")], hasMore: true });
  await old;
  assert.deepEqual(ids(app), ["new"]);
  assert.equal(app.state.hasMore, false);
  assert.equal(app.state.loading, false);
});

test("an obsolete tab response cannot clear loading or render before the new tab", async () => {
  const app = searchHarness();
  const old = app.fetchPage(true);
  app.state.tab = "favorites";
  const current = app.fetchPage(true);
  assert.equal(app.requests.length, 2);
  assert.equal(app.requests[1].args[1], "favorites");
  app.requests[0].resolve({ items: [game("all")], hasMore: true });
  await old;
  assert.equal(app.state.loading, true);
  assert.deepEqual(ids(app), []);
  await app.fetchPage(false);
  assert.equal(app.requests.length, 2);
  app.requests[1].resolve({ items: [game("favorite")], hasMore: false });
  await current;
  assert.deepEqual(ids(app), ["favorite"]);
  assert.equal(app.state.loading, false);
});

test("pagination appends at the current offset and ignores duplicate scroll requests", async () => {
  const app = searchHarness();
  const first = app.fetchPage(true);
  app.requests[0].resolve({ items: [game("one"), game("two")], hasMore: true });
  await first;
  const next = app.fetchPage(false);
  await app.fetchPage(false);
  assert.equal(app.requests.length, 2);
  assert.equal(app.requests[1].args[2], 2);
  app.requests[1].resolve({ items: [game("three")], hasMore: false });
  await next;
  assert.deepEqual(ids(app), ["one", "two", "three"]);
  assert.equal(app.state.offset, 3);
});

test("a reset discards a pending pagination response", async () => {
  const app = searchHarness();
  const first = app.fetchPage(true);
  app.requests[0].resolve({ items: [game("one")], hasMore: true });
  await first;
  const next = app.fetchPage(false);
  app.state.query = "replacement";
  const reset = app.fetchPage(true);
  assert.equal(app.requests[2].args[2], 0);
  app.requests[2].resolve({ items: [game("replacement")], hasMore: false });
  await reset;
  app.requests[1].resolve({ items: [game("obsolete-page")], hasMore: true });
  await next;
  assert.deepEqual(ids(app), ["replacement"]);
  assert.equal(app.state.offset, 1);
  assert.equal(app.state.hasMore, false);
});

// Prépare un formulaire manuel valide. Chaque scénario modifie ensuite
// seulement le champ à vérifier et envoie le formulaire comme dans l’interface.
function processForm(app) {
  const form = app.getNode("#processForm");
  const inputs = ["pName", "pExe", "pDuration", "pVisible"].map((id) => app.getNode("#" + id));
  const buttons = [element(), app.getNode("#saveProcessPreset")];
  app.getNode("#pName").value = "Custom Game";
  app.getNode("#pExe").value = "win64/game.exe";
  app.getNode("#pDuration").value = "5";
  app.getNode("#pVisible").checked = true;
  form.queries.set("input", inputs);
  form.queries.set("button", buttons);
  form.reportValidity = () => inputs.every((input) => !input.validityMessage);
  app.bindProcessForm();
  return { form, buttons, submit: () => form.listeners.get("submit")({ preventDefault() {} }) };
}

test("manual processes launch without Discord and block duplicate submissions while pending", async () => {
  const calls = [];
  let resolveLaunch;
  const runningGames = [{ kind: "process", gameId: "custom", name: "Custom Game", started: 1 }];
  const app = harness({ api: {
    launch(payload) { calls.push(["launch", payload]); return new Promise((resolve) => { resolveLaunch = resolve; }); },
    status() { calls.push(["status"]); return { runningGames }; },
    bootstrap() { return { recents: [] }; },
  } });
  const controls = processForm(app);
  const pending = controls.submit();
  assert.equal(calls[0][0], "launch");
  assert.deepEqual(JSON.parse(JSON.stringify(calls[0][1])), {
    method: "process", name: "Custom Game", exe: "win64/game.exe", durationMinutes: 5, visibleWindow: true,
  });
  assert.equal(controls.buttons.every((button) => button.disabled), true);
  await controls.submit();
  assert.equal(calls.length, 1);
  resolveLaunch({ ok: true, code: "process_started", runningGames });
  await pending;
  assert.equal(controls.buttons.every((button) => !button.disabled), true);
  assert.equal(app.state.runningGames.length, 1);
});

test("manual process validation rejects absolute paths, traversal, missing .exe and invalid durations", async () => {
  const calls = [];
  const app = harness({ api: { launch(payload) { calls.push(payload); } } });
  const controls = processForm(app);
  for (const exe of ["C:\\game.exe", "../game.exe", "/tmp/game.exe", "game.bat", "win64//game.exe", ".exe", "con.exe"]) {
    app.getNode("#pExe").value = exe;
    await controls.submit();
    assert.ok(app.getNode("#pExe").validityMessage, exe);
  }
  app.getNode("#pExe").value = "game.exe";
  for (const duration of ["-1", "1.5", "1441", "NaN"]) {
    app.getNode("#pDuration").value = duration;
    await controls.submit();
    assert.ok(app.getNode("#pDuration").validityMessage, duration);
  }
  app.getNode("#pDuration").value = "0";
  app.getNode("#pName").value = "   ";
  await controls.submit();
  assert.ok(app.getNode("#pName").validityMessage);
  assert.equal(calls.length, 0);
});

test("a specific local time replaces the duration in process presets", async () => {
  const calls = [];
  const app = harness({ api: { save_preset(value) {
    calls.push(value);
    return { ok: true, presets: [{ id: "timed", ...value }] };
  } } });
  processForm(app);
  app.getNode("#pModeAt").onclick();
  const clock = app.getNode("#pStopAt");
  const save = app.getNode("#saveProcessPreset");
  clock.value = "25:00";
  await save.onclick();
  assert.equal(calls.length, 0);
  clock.value = "21:40";
  await save.onclick();
  assert.equal(calls[0].durationMinutes, 0);
  assert.equal(calls[0].stopAt, "21:40");
  app.getNode("#pModeIn").onclick();
  await save.onclick();
  assert.equal(calls[1].durationMinutes, 5);
  assert.equal(calls[1].stopAt, undefined);
});

test("game details launch a process with the selected stop time", async () => {
  let payload;
  const app = harness({ api: {
    launch(value) { payload = value; return { ok: true, runningGames: [] }; },
    status() { return { runningGames: [] }; },
    bootstrap() { return { recents: [] }; },
  } });
  app.openGame({ ...game("test"), exe: "game.exe" });
  app.getNode("#mModeAt").onclick();
  app.getNode("#mStopAt").value = "00:05";
  await app.getNode("#mLaunch").onclick();
  assert.equal(payload.stopAt, "00:05");
  assert.equal(payload.durationMinutes, 0);
  assert.equal(payload.method, "process");
});

// Les deux sessions portent volontairement le même nom. Seul l’identifiant
// de la première doit être envoyé à Rust quand son minuteur change.
test("an active timer can be set, edited and removed for just one instance", async () => {
  const first = { kind: "process", instanceId: "one", name: "Game", pid: 123, started: 1 };
  const second = { ...first, instanceId: "two", pid: 456 };
  const calls = [];
  const app = harness({ api: {
    schedule_game(id, timer) {
      calls.push({ id, ...timer });
      const deadline = timer.stopAt || timer.durationMinutes ? 1700000000 : null;
      return { ok: true, runningGames: [{ ...first, ...timer, deadline }, second] };
    },
  } });
  app.state.runningGames = [first, second];
  const submit = () => app.getNode("#timerForm").onsubmit({ preventDefault() {} });
  app.openTimer("one");
  app.getNode("#sDuration").value = "0";
  await submit();
  assert.equal(calls.length, 0);
  app.getNode("#sDuration").value = "2";
  await submit();
  assert.match(app.getNode("#nowPlaying").innerHTML, /data-deadline="1700000000"/);
  app.openTimer("one");
  app.getNode("#sModeAt").onclick();
  app.getNode("#sStopAt").value = "23:12";
  await submit();
  app.openTimer("one");
  assert.equal(app.getNode("#sDuration").disabled, true);
  await app.getNode("#removeTimer").onclick();
  assert.deepEqual(calls, [
    { id: "one", durationMinutes: 2 },
    { id: "one", durationMinutes: 0, stopAt: "23:12" },
    { id: "one", durationMinutes: 0 },
  ]);
  assert.equal(app.state.runningGames[1], second);
  assert.doesNotMatch(app.getNode("#nowPlaying").innerHTML, /data-deadline/);
});

test("an expired session closes its timer editor", () => {
  const app = harness();
  app.state.runningGames = [{ kind: "process", instanceId: "one", name: "Game", pid: 123 }];
  app.openTimer("one");
  app.state.runningGames = [];
  app.renderNowPlaying();
  assert.equal(app.state.timerId, null);
  assert.equal(app.getNode("#modalRoot").innerHTML, "");
});

test("saving a process preset retains its method, duration and visibility and restores controls", async () => {
  let payload;
  const app = harness({ api: { save_preset(value) {
    payload = value;
    return { ok: true, presets: [{ id: "process-one", ...value }] };
  } } });
  const controls = processForm(app);
  await app.getNode("#saveProcessPreset").onclick();
  assert.equal(payload.method, "process");
  assert.equal(payload.durationMinutes, 5);
  assert.equal(payload.visibleWindow, true);
  assert.equal(app.state.counts.presets, 1);
  assert.match(app.getNode("#presetGrid").innerHTML, /win64\/game\.exe · 5 min/);
  assert.equal(controls.buttons.every((button) => !button.disabled), true);
});

test("a failed manual launch or preset save restores controls and keeps existing presets", async () => {
  const app = harness({ api: {
    launch: async () => ({ ok: false, message: "launch failed" }),
    save_preset: async () => ({ ok: false, message: "save failed" }),
  } });
  app.state.presets = [{ id: "existing" }];
  const controls = processForm(app);
  await controls.submit();
  assert.equal(controls.buttons.every((button) => !button.disabled), true);
  await app.getNode("#saveProcessPreset").onclick();
  assert.equal(controls.buttons.every((button) => !button.disabled), true);
  assert.equal(app.state.presets[0].id, "existing");
  assert.equal(app.getNode("#toasts").children.at(-1).className, "toast err");
});

test("process presets use stable process IDs without checking Discord first", async () => {
  const calls = [];
  const app = harness({ api: {
    launch(payload) { calls.push(["launch", payload]); return { ok: true, code: "process_started", runningGames: [] }; },
    status() { calls.push(["status"]); return { runningGames: [] }; },
    bootstrap: async () => ({ recents: [] }),
  } });
  app.state.presets = [{ id: "manual", method: "process", name: "Manual", exe: "game.exe", durationMinutes: 10, visibleWindow: true, icon: "test.png" }];
  const button = element({ presetPlay: "manual" });
  app.getNode("#presetGrid").queries.set("[data-preset-play]", [button]);
  app.renderPresets();
  await button.onclick();
  assert.equal(calls[0][0], "launch");
  assert.equal(calls[0][1].method, "process");
  assert.equal(calls[0][1].gameId, "preset:manual");
  assert.equal(calls[0][1].icon, "test.png");
  assert.equal(calls[0][1].visibleWindow, true);
  assert.equal(button.disabled, false);
});

test("process recents populate the manual form before considering an application ID", async () => {
  const calls = [];
  const app = harness({ api: { get_game(id) { calls.push(id); } } });
  const card = element({ recent: "recent-process" });
  app.getNode("#recentRow").queries.set("[data-recent]", [card]);
  app.state.recents = [{ id: "recent-process", method: "process", appId: "1234567890", name: "Recent", exe: "folder/game.exe", durationMinutes: 15, visibleWindow: true }];
  app.renderRecents();
  await card.onclick();
  assert.equal(app.state.view, "custom");
  assert.equal(app.getNode("#pName").value, "Recent");
  assert.equal(app.getNode("#pExe").value, "folder/game.exe");
  assert.equal(app.getNode("#pDuration").value, "15");
  assert.equal(app.getNode("#pVisible").checked, true);
  assert.equal(app.getNode("#pName").focused, true);
  assert.equal(app.getNode("#cAppId").value, "");
  assert.equal(calls.length, 0);
});

test("now-playing displays process count, PID, relative executable and remaining-time deadline", () => {
  const app = harness();
  const started = Math.floor(Date.now() / 1000) - 30;
  app.state.runningGames = [
    { kind: "process", gameId: "one", name: "One", pid: 123, exe: "game.exe", relativeExe: "win64/game.exe", started, durationMinutes: 5 },
    { kind: "process", gameId: "two", name: "Two", pid: 456, exe: "other.exe", started, durationMinutes: 0 },
  ];
  app.renderNowPlaying();
  const html = app.getNode("#nowPlaying").innerHTML;
  assert.match(html, /now\.activeCount:2/);
  assert.match(html, /data-stop-all-processes/);
  assert.match(html, /win64\/game\.exe · PID 123/);
  assert.match(html, new RegExp('data-deadline="' + (started + 300) + '"'));
  assert.equal((html.match(/data-now-remaining/g) || []).length, 1);
});

test("remaining-time ticks clamp at zero", () => {
  const app = harness();
  const timer = element({ deadline: Math.floor(Date.now() / 1000) - 20 });
  app.getNode("[data-now-remaining]").queries.set("[data-now-remaining]", [timer]);
  app.tickTimer();
  assert.equal(timer.textContent, "00:00");
});

test("stop all processes retains the Rich Presence returned by the backend", async () => {
  const rpc = { kind: "rpc", name: "Presence", started: 1 };
  let count = 0;
  const app = harness({ api: { stop_all_processes: async () => { count++; return { ok: true, running: rpc, runningGames: [] }; } } });
  app.state.running = rpc;
  app.state.runningGames = [{ kind: "process", name: "Process", gameId: "one" }];
  const button = element();
  app.getNode("#nowPlaying").queries.set("[data-stop-all-processes]", [button]);
  app.renderNowPlaying();
  await button.onclick();
  assert.equal(count, 1);
  assert.equal(app.state.running.kind, "rpc");
  assert.equal(app.state.runningGames.length, 0);
  assert.equal(button.disabled, false);
});

test("failed settings saves restore settings and controls and show an error", async () => {
  const app = harness({ api: { save_settings: async () => ({ ok: false, code: "save_failed" }) } });
  app.state.settings = { lang: "fr", accent: "blurple", reduced_motion: false, playtime_hours: 2 };
  await app.saveSettings({ accent: "rose", reduced_motion: true, playtime_hours: 10 }, false);
  assert.equal(app.state.settings.accent, "blurple");
  assert.equal(app.getNode("#optMotion").checked, false);
  assert.equal(app.getNode("#optPlaytimeHours").value, "2");
  assert.equal(app.getNode("#toasts").children.length, 1);
  assert.equal(app.getNode("#toasts").children[0].className, "toast err");
  assert.match(app.getNode("#toasts").children[0].innerHTML, /toast\.saveFailed/);
});

test("quest batch skips missing, RPC-only and active titles and continues after errors", async () => {
  const calls = [];
  const runningGames = [{gameId:"Active",instanceId:"1",name:"Active"}];
  const app = harness({api:{
    discord_quest_snapshot:()=>({ok:true,games:["Missing","RPC","Active","Broken","Good"]}),
    search_games:name=>({items:[{name:name+" II",exe:"wrong.exe",id:"wrong"},
      {name,id:name,exe:name==="RPC" || name==="Missing" ? null : "game.exe"}]}),
    launch(payload){
      calls.push([payload.gameId,payload.method]);
      if(payload.name==="Broken") return {ok:false};
      runningGames.push({...payload,instanceId:"2"});
      return {ok:true,runningGames};
    },
    status:()=>({runningGames})
  }});
  app.state.runningGames=runningGames;
  await app.loadDiscordQuests();
  await Promise.all([app.launchQuestGames(),app.launchQuestGames()]);
  assert.deepEqual(calls,[["Broken","process"],["Good","process"]]);
  assert.match(app.getNode("#questsList").innerHTML,/quests.missing.*quests.missing.*quests.active.*quests.error.*quests.started/);
  assert.equal(app.getNode("#questsLaunch").disabled,false);
});
