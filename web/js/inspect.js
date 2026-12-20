import { e, guard } from "./ui.js";

const questErrors = new Map([
  ["discord_window_not_found", "quests.discordMissing"],
  ["quest_window_minimized", "quests.minimized"],
  ["quest_home_not_visible", "quests.prompt"]
]);

// Cette vue n’a qu’une fonction de lecture. Les noms ne deviennent jamais
// des liens, des boutons, des identifiants de catalogue ou des commandes.
export function questList({ $, t }, read) {
  const button = $("#questsRefresh");
  const list = $("#questsList");
  const status = $("#questsStatus");
  return guard(() => [button], async () => {
    list.innerHTML = "";
    status.textContent = t("quests.reading");
    const result = await read();
    if (!result.ok || !Array.isArray(result.games)) {
      status.textContent = t(questErrors.get(result.code) || "quests.failed");
      return;
    }
    const names = new Set(result.games.filter(name => typeof name === "string")
      .map(name => name.trim()).filter(Boolean));
    list.innerHTML = Array.from(names, name => `<li dir="auto">${e(name)}</li>`).join("");
    status.textContent = t(names.size ? "quests.games" : "quests.empty");
  });
}

async function copyReport(doc, host, text) {
  try {
    await host.navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Certaines versions de WebView2 ne donnent pas accès au presse-papiers.
    const input = doc.createElement("textarea");
    try {
      input.value = text;
      doc.body.appendChild(input);
      input.select();
      return doc.execCommand("copy");
    } catch {
      return false;
    } finally {
      input.remove();
    }
  }
}

export function diagnostics({ $, api, doc, host, number, t, toast }) {
  const button = $("#diagRefresh");
  $("#diagCopy").onclick = async () => {
    const success = await copyReport(doc, host, $("#diagReport").textContent);
    toast(t(success ? "toast.copied" : "toast.error"), "", success ? "ok" : "err");
  };
  return guard(() => [button], async () => {
    const result = await api("diagnostics");
    if (!result.ok) return toast(t("toast.error"), result.message, "err");
    const { discord = {}, pipes = [], rpc = {}, library = {}, detections = [] } = result;
    const libraryState = ["ready", "loading"].includes(library.state) ? library.state : "error";
    const stats = [
      ["client", t(discord.running ? "diag.running" : "diag.stopped"),
        discord.version ? "v" + discord.version : "—", discord.running ? "ok" : "warn"],
      ["ipc", pipes.join(" · ") || t("status.none"), "discord-ipc", pipes.length ? "ok" : "err"],
      ["rpc", t(rpc.connecte ? "diag.on" : "diag.off"), rpc.client_id || "—", rpc.connecte ? "ok" : "warn"],
      ["catalog", t("diag." + libraryState), number(library.count) + " " + t("status.games"),
        { ready: "ok", loading: "warn", error: "err" }[libraryState]]
    ];
    $("#statGrid").innerHTML = stats.map(([label, value, note, color]) => `<div class="stat">
      <div class="stat-label">${t("diag." + label)}</div>
      <div class="stat-value"><span class="status-dot ${color}"></span>${e(value)}</div>
      <div class="stat-sub">${e(note)}</div>
    </div>`).join("");
    $("#diagEvents").textContent = number(result.events) + " " + t("diag.changes");
    $("#detectList").innerHTML = [...detections].reverse().map(({ time, game }) =>
      `<div class="detect-item"><span class="detect-time">${e(time)}</span><span class="detect-game">${e(game)}</span></div>`
    ).join("") || `<div class="detect-empty">${t("diag.noDetection")}</div>`;
    $("#diagReport").textContent = result.text || "";
  });
}
