import { e, guard, icon, initials, picture } from "./ui.js";
import { schedule } from "./schedule.js";

// Le formulaire ne désigne jamais un fichier à ouvrir. Le programme Rust
// contrôle également les noms et la portée du chemin avant toute opération.
export function validExecutable(path) {
  const segments = path.split("/");
  if (path.length > 240 || !/^.+\.exe$/i.test(segments.at(-1))) return false;
  return segments.every(part => {
    const stem = part.split(".")[0].trimEnd();
    const device = /^(?:con|prn|aux|nul|(?:com|lpt)[1-9¹²³])$/i;
    return part && !/[<>:"|?*\x00-\x1f]|[. ]$/.test(part) && !device.test(stem);
  });
}

const fields = {
  appId: "#cAppId", name: "#cName", details: "#cDetails", state: "#cState",
  largeImage: "#cImage", largeText: "#cImageText"
};
const validId = id => /^\d{10,}$/.test(id);

function presetCaption(item, t) {
  if (item.method !== "process") return item.details || "App ID " + item.appId;
  let time = "";
  if (item.stopAt) time = t("timer.end", { time: item.stopAt });
  else if (item.durationMinutes > 0) time = item.durationMinutes + " min";
  return [item.exe, time].filter(Boolean).join(" · ");
}

export function custom(ctx) {
  const { $, all, api, host, state, t, toast } = ctx;
  let timer;
  let previewTimer;
  let revision = 0;
  let resolved = null;
  let suggestedName = "";
  let windowDefault;

  // Les anciens presets et les activités récentes peuvent omettre la case.
  // Une valeur false explicite reste le choix de cette session.
  function windowVisible(override) {
    return typeof override === "boolean" ? override : state.settings.show_fake_window !== false;
  }

  // Conserver le choix manuel quand on change d'onglet, de langue ou de thème.
  function syncWindowDefault() {
    const visible = windowVisible();
    if (visible === windowDefault) return;
    windowDefault = visible;
    $("#pVisible").checked = visible;
  }

  function renderPresets() {
    const list = $("#presetGrid");
    list.innerHTML = state.presets.map(item => `<div class="preset-card" data-preset="${e(item.id)}">
      <div class="preset-art">${picture(!state.settings.eco && item.icon, "sparkles")}</div>
      <div style="min-width:0">
        <div class="preset-name">${e(item.name)}</div>
        <div class="preset-sub">${e(presetCaption(item, t))}</div>
      </div>
      <div class="preset-actions">
        <button class="iconbtn" data-preset-play="${e(item.id)}" title="${t("common.launch")}">${icon("play")}</button>
        <button class="iconbtn" data-preset-del="${e(item.id)}" title="${t("common.delete")}">${icon("trash")}</button>
      </div>
    </div>`).join("") || `<div class="empty-inline">${t("custom.emptyPresets")}</div>`;
    for (const button of all("[data-preset-play]", list)) {
      button.onclick = guard(() => [button], () => {
        const item = state.presets.find(record => String(record.id) === button.dataset.presetPlay);
        if (!item) return;
        const { name, icon, exe, stopAt, visibleWindow, durationMinutes, appId, details, state: status, largeImage, largeText } = item;
        return ctx.activity.launch(item.method === "process"
          ? { method: "process", gameId: "preset:" + item.id, name, icon, exe, stopAt,
              visibleWindow: windowVisible(visibleWindow), durationMinutes: Number(durationMinutes) || 0 }
          : { method: "rpc", name, icon, appId, details, state: status, largeImage, largeText });
      });
    }
    for (const button of all("[data-preset-del]", list)) {
      button.onclick = guard(() => [button], () => changePreset("delete_preset", button.dataset.presetDel));
    }
  }

  async function changePreset(command, argument) {
    const result = await api(command, argument);
    if (!result.ok || !Array.isArray(result.presets)) return toast(t("toast.saveFailed"), result.message, "err");
    state.presets = result.presets;
    state.counts.presets = result.presets.length;
    ctx.badges();
    renderPresets();
    toast(t(command === "save_preset" ? "toast.presetSaved" : "toast.presetDeleted"), argument.name);
  }

  function processValues() {
    const nameInput = $("#pName");
    const file = $("#pExe");
    const name = nameInput.value.trim();
    const exe = file.value.trim().replaceAll("\\", "/");
    const options = timer.read();
    nameInput.setCustomValidity(name ? "" : t("process.invalid"));
    file.setCustomValidity(validExecutable(exe) ? "" : t("process.invalid"));
    if (!options || !$("#processForm").reportValidity()) return null;
    return { method: "process", name, exe, visibleWindow: !!$("#pVisible").checked, ...options };
  }

  function presenceValues(save) {
    const values = Object.fromEntries(Object.entries(fields).map(([field, selector]) => [field, $(selector).value.trim()]));
    if (!validId(values.appId)) {
      toast(t("toast.invalidId"), t("toast.invalidIdMsg"), "err");
      return null;
    }
    if (save && !values.name) {
      toast(t("toast.error"), t("custom.label"), "err");
      return null;
    }
    return save ? values : { ...values, name: values.name || t("custom.unknownApp"), method: "rpc", gameId: null, icon: null };
  }

  // Les deux formulaires partagent le même cycle de validation et d’envoi.
  // Une lecture de l’aperçu ne passe jamais par ces actions explicites.
  function bindForm(selector, saveButton, read) {
    const form = $(selector);
    const submit = guard(() => all("button", form), save => {
      const payload = read(save);
      if (payload) return save ? changePreset("save_preset", payload) : ctx.activity.launch(payload);
    });
    $(saveButton).onclick = () => submit(true);
    form.addEventListener("submit", event => {
      event.preventDefault();
      return submit(false);
    });
  }

  function preview() {
    const label = $("#cName").value.trim();
    const placeholder = $("#cAppId").value.trim() ? e(initials(label)) : icon("sparkles");
    $("#pvArt").innerHTML = !state.settings.eco && resolved?.icon ? picture(resolved.icon) : `<div class="pv-fallback">${placeholder}</div>`;
    $("#pvName").textContent = label || resolved?.name || t("custom.unknownApp");
    $("#pvDetails").textContent = $("#cDetails").value.trim() || t("detail.detailsPh");
    const info = $("#cState").value.trim();
    $("#pvState").textContent = info;
    $("#pvState").style.display = info ? "block" : "none";
  }

  function resolve(defer) {
    const request = ++revision;
    const id = $("#cAppId").value.trim();
    const name = $("#cName");
    host.clearTimeout(previewTimer);
    if (suggestedName && name.value === suggestedName) name.value = "";
    suggestedName = "";
    resolved = null;
    preview();
    if (!validId(id)) return;
    async function lookup() {
      const result = await api("resolve_app", id);
      if (request !== revision || !result.found) return;
      resolved = result;
      if (!name.value.trim() && result.name) {
        suggestedName = result.name;
        name.value = suggestedName;
      }
      preview();
    }
    if (defer) previewTimer = host.setTimeout(lookup, 600);
    else return lookup();
  }

  function edit(item) {
    ctx.navigate("custom");
    if (item.method !== "process") {
      suggestedName = "";
      for (const [field, selector] of Object.entries(fields)) $(selector).value = item[field] || "";
      $("#cAppId").value ||= item.id || "";
      return resolve(false);
    }
    $("#steamSource").classList.add("hidden");
    $("#pName").value = item.name || "";
    $("#pExe").value = item.relativeExe || item.exe || "";
    $("#pVisible").checked = windowVisible(item.visibleWindow);
    timer.set(item);
    for (const field of all("#processForm input")) field.setCustomValidity("");
    $("#pName").focus();
  }

  function bind() {
    syncWindowDefault();
    timer = schedule(ctx, "p");
    bindForm("#processForm", "#saveProcessPreset", processValues);
    bindForm("#customForm", "#savePreset", presenceValues);
    for (const field of all("input", $("#processForm"))) {
      field.addEventListener("input", () => field.setCustomValidity(""));
    }
    for (const [key, selector] of Object.entries(fields)) {
      $(selector).oninput = () => {
        if (key === "appId") return resolve(true);
        if (key === "name") suggestedName = "";
        preview();
      };
    }
  }

  return { bind, renderPresets, preview, edit, syncWindowDefault, refreshTimer: () => timer?.refresh() };
}
