import { e, guard, icon, picture } from "./ui.js";
import { clock, deadlineLabel, elapsed, schedule } from "./schedule.js";

// L’échéance renvoyée par Rust est prioritaire. L’ancienne forme, sans
// échéance, peut encore apparaître dans les données d’une version précédente.
function ending(session) {
  if (session.kind !== "process") return 0;
  const minutes = Number(session.durationMinutes);
  return Number(session.deadline) || (minutes > 0 ? Number(session.started) + 60 * minutes : 0);
}

function sessionLine(item, t, now) {
  const process = item.kind === "process";
  const info = process
    ? [item.relativeExe || item.exe, item.pid && `PID ${item.pid}`]
    : [item.details, item.state];
  const metadata = info.filter(Boolean).join(" · ") || (item.appId ? "App ID " + item.appId : "");
  const visibility = process
    ? item.visibleWindow === false ? "now.hidden"
      : item.windowReady === false ? "now.missing"
      : item.windowReady === true ? "now.visible" : ""
    : item.connected === false ? "now.disconnected" : "";
  const canEditPresence = process && /^\d{10,}$/.test(String(item.gameId));
  const end = ending(item);
  const start = Number(item.started) || 0;
  const id = e(item.instanceId);
  const timer = end ? t("timer.end", { time: clock(new Date(1000 * end)) }) : t("timer.button");
  const stop = process
    ? `data-stop-game="${id}" aria-label="${e(t("now.stopInstance", { name: item.name, pid: item.pid || "—" }))}"`
    : 'data-stop-presence="1"';

  return `<div class="now">
    <div class="now-art">${picture(item.icon || item.banner, "zap")}</div>
    <div class="now-body">
      <div class="now-kicker"><span class="pulse-dot"></span>${t("now.playing")} · ${t(process ? "now.method.process" : "now.method.rpc")}</div>
      <div class="now-name">${e(item.name || "—")}</div>
      <div class="now-meta">${e(metadata)}</div>
      ${visibility ? `<div class="now-meta session-status">${t(visibility)}</div>` : ""}
    </div>
    <div class="now-time-group">
      <div class="now-timer" data-now-timer data-started="${start}">${elapsed(now - start)}</div>
      ${end ? `<div class="now-remaining">${t("now.remaining")}
        <span data-now-remaining data-deadline="${end}">${elapsed(end - now)}</span></div>` : ""}
    </div>
    ${canEditPresence ? `<button class="btn btn--ghost" data-edit-presence="${id}">${t("now.presence")}</button>` : ""}
    ${process ? `<button class="btn btn--ghost${end ? " timer-active" : ""}" data-schedule-game="${id}"
      aria-label="${e(timer + " · " + item.name)}">${icon("clock")}<span>${e(timer)}</span></button>` : ""}
    <button class="btn btn--danger" ${stop}>${icon("stop")}<span>${t("now.stop")}</span></button>
  </div>`;
}

export function activities(ctx) {
  const { $, all, api, modal, state, t, toast } = ctx;
  const seconds = () => Math.floor(Date.now() / 1000);
  const launchedAt = seconds();
  const pendingWindows = new Map();
  let lastMinute = -1;
  let previous = "";

  function tick() {
    const now = seconds();
    for (const node of all("[data-now-timer]")) node.textContent = elapsed(now - Number(node.dataset.started));
    for (const node of all("[data-now-remaining]")) node.textContent = elapsed(Number(node.dataset.deadline) - now);
    const hours = Math.min(87_600, Math.max(0, Number(state.settings.playtime_hours) || 0));
    $("#pvTime").textContent = elapsed(hours * 3600 + now - launchedAt);
    const minute = Math.floor(now / 60);
    if (lastMinute !== minute) {
      modal.current?.timer?.refresh();
      if (state.view === "custom") ctx.custom.refreshTimer();
      lastMinute = minute;
    }
  }

  function apply(result) {
    if ("running" in result) state.running = result.running;
    if (Array.isArray(result.runningGames)) state.runningGames = result.runningGames;
    render();
  }

  function render() {
    const games = state.runningGames;
    for (const [id, name] of pendingWindows) {
      const current = games.find(row => row.instanceId === id);
      if (current && current.windowReady == null) continue;
      pendingWindows.delete(id);
      if (!current) toast(t("toast.processExited"), name, "err");
      else if (!current.windowReady) toast(t("now.missing"), name, "err");
    }
    const editing = modal.current?.sessionId;
    if (editing && !games.some(item => item.instanceId === editing)) {
      modal.close();
      toast(t("timer.done"), "", "info");
    }
    ctx.library.syncButtons();
    const sessions = [...games];
    if (state.running && (state.running.kind === "rpc" || !games.length)) sessions.unshift(state.running);
    // Calculer le temps à l’écran sans reconstruire et défocaliser les boutons
    // lors de chaque sondage. La donnée « elapsed » change toutes les secondes.
    const signature = JSON.stringify([state.settings.lang, state.settings.eco, sessions], (key, v) => key === "elapsed" ? undefined : v);
    if (signature === previous) return;
    previous = signature;
    const panel = $("#nowPlaying");
    const count = sessions.filter(row => row.kind === "process").length;
    const title = count ? `<div class="section-head process-running-head">
      <h2>${t("now.activeCount", { count })}</h2>
      <button class="btn btn--danger" data-stop-all-processes>${icon("stop")}<span>${t("now.stopAll")}</span></button>
    </div>` : "";
    const now = seconds();
    panel.innerHTML = title + sessions.map(row => sessionLine(state.settings.eco ? {...row,icon:null,banner:null} : row, t, now)).join("");
    const bind = (selector, action) => {
      for (const button of all(selector, panel)) {
        button.onclick = guard(() => [button], () => action(button.dataset));
      }
    };
    bind("[data-stop-all-processes]", () => stop("stop_all_processes"));
    bind("[data-stop-game]", data => stop("stop_game", data.stopGame));
    bind("[data-stop-presence]", () => stop("stop_presence"));
    // Ouvrir la fiche sans publier. Seul le bouton de présence de la fiche
    // demande à Discord de mettre à jour le profil.
    bind("[data-edit-presence]", data => {
      const current = state.runningGames.find(row => row.instanceId === data.editPresence);
      if (current) ctx.library.showDetails({ id: current.gameId, name: current.name,
        icon: current.icon, banner: current.banner, sessionOnly: true });
    });
    bind("[data-schedule-game]", data => editTimer(data.scheduleGame));
  }

  async function stop(method, ...args) {
    const origin = modal.current;
    const response = await api(method, ...args);
    if (!response.ok) return toast(t("toast.error"), response.message, "err");
    modal.close(origin);
    apply(response);
    const message = {
      stop_game: "toast.processStopped", stop_presence: "toast.stopped",
      stop_all_processes: "toast.processesStopped"
    };
    toast(t(message[method]));
  }

  // Tous les points d’entrée de la bibliothèque et des formulaires convergent
  // ici. Seule la présence nécessite une connexion locale à Discord.
  async function launch(payload) {
    const origin = modal.current;
    const process = payload.method === "process";
    if (!process) {
      const current = await api("status");
      if (current.discord) {
        state.discord = current.discord;
        ctx.badges();
      }
      if (!current.discord?.ipc) return toast(t("toast.nodiscord"), t("toast.nodiscordMsg"), "err");
    }
    const result = await api("launch", payload);
    if (!result.ok) {
      if (result.code === "invalid_id") return toast(t("toast.invalidId"), t("toast.invalidIdMsg"), "err");
      return toast(t("toast.launchFailed"), result.message || t("toast.error"), "err");
    }
    modal.close(origin);
    apply(result);
    if (process && result.startedInstance) {
      const current = state.runningGames.find(row => row.instanceId === result.startedInstance);
      if (!current) toast(t("toast.processExited"), payload.name, "err");
      else if (current.visibleWindow && current.windowReady !== true) {
        pendingWindows.set(result.startedInstance, payload.name);
        toast(t("toast.processPending"), payload.name, "info");
      } else toast(t("toast.processStarted"), payload.name);
    } else toast(t(process ? "toast.processStarted" : "toast.started"), payload.name);
    await ctx.library.refreshRecents();
  }

  function editTimer(id) {
    const current = state.runningGames.find(item => item.instanceId === id);
    if (!current) return;
    const dialog = modal.show(`<form class="modal timer-modal" role="dialog" aria-modal="true"
        aria-labelledby="timerTitle" id="timerForm">
        <button type="button" class="modal-close" aria-label="${t("common.close")}">${icon("close")}</button>
        <h2 id="timerTitle">${t("timer.title")}</h2>
        <p class="timer-game">${e(current.name)} · PID ${Number(current.pid)}</p>
        <div id="sSchedule"></div>
        <div class="timer-actions">
          ${current.deadline ? `<button type="button" id="removeTimer" class="btn btn--ghost">${t("timer.remove")}</button>` : ""}
          <button type="submit" class="btn btn--primary">${icon("clock")}${t("timer.set")}</button>
        </div>
      </form>`, id);
    dialog.timer = schedule(ctx, "s", current);
    const save = guard(() => all("#timerForm .timer-actions button"), async options => {
      if (!options) return;
      const response = await api("schedule_game", id, options);
      if (modal.current !== dialog) return;
      if (!response.ok) return toast(t("toast.error"), response.message || t("timer.done"), "err");
      modal.close(dialog);
      apply(response);
      const updated = state.runningGames.find(item => item.instanceId === id);
      if (updated) toast(updated.deadline ? deadlineLabel(new Date(updated.deadline * 1000), t) : t("timer.removed"), current.name);
    });
    $("#timerForm").onsubmit = event => {
      event.preventDefault();
      return save(dialog.timer.read());
    };
    if (current.deadline) $("#removeTimer").onclick = () => save({ durationMinutes: 0 });
    const field = $(current.stopAt ? "#sStopAt" : "#sDuration");
    field.focus();
    if (!current.stopAt) field.select();
  }

  return { tick, apply, render, editTimer, launch, stopPresence: () => stop("stop_presence") };
}
