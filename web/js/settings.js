const options = {
  optMotion: "reduced_motion",
  optStartup: "start_with_windows",
  optAutoRefresh: "auto_refresh",
  optFakeWindow: "show_fake_window"
};
const hours = value => Math.max(0, Math.min(87_600, Math.floor(Number(value) || 0)));

export function settings(ctx) {
  const { $, all, api, doc, state, t, toast } = ctx;

  function renderControls() {
    const values = { show_fake_window: true, ...state.settings };
    const accent = values.accent || "blurple";
    doc.body.className = "accent-" + accent;
    doc.body.classList.toggle("reduced-motion", !!values.reduced_motion);
    doc.documentElement.lang = values.lang === "en" ? "en" : "fr";
    for (const [id, key] of Object.entries(options)) $("#" + id).checked = !!values[key];
    $("#optPlaytimeHours").value = String(hours(values.playtime_hours));
    $("#dataPath").textContent = state.dataDir;
    for (const node of all("#langSeg button")) {
      node.classList.toggle("active", node.dataset.lang === doc.documentElement.lang);
    }
    for (const node of all("#swatches .swatch")) {
      node.classList.toggle("active", node.dataset.accent === accent);
    }
  }

  function render() {
    renderControls();
    // Seule la préférence confirmée doit modifier le formulaire personnalisé.
    ctx.custom.syncWindowDefault();
  }

  // Sérialiser les modifications. Une sauvegarde qui échoue repart des dernières
  // valeurs confirmées, y compris si un autre bouton a été activé entre-temps.
  let pending = Promise.resolve();
  function save(patch, silent = true) {
    const request = pending.then(async () => {
      const before = state.settings;
      state.settings = { ...before, ...patch };
      renderControls();
      const result = await api("save_settings", patch);
      state.settings = result.settings || (result.ok ? state.settings : before);
      if (typeof result.startup === "boolean") state.settings.start_with_windows = result.startup;
      render();
      if (state.settings.lang !== before.lang) ctx.refreshLocale();
      if (!result.ok) toast(t("toast.saveFailed"), result.message, "err");
      else if (!silent) toast(t("settings.saved"));
      return result;
    });
    pending = request.catch(() => {});
    return request;
  }

  function bind() {
    for (const node of all("#langSeg button")) node.onclick = () => save({ lang: node.dataset.lang });
    for (const node of all("#swatches .swatch")) node.onclick = () => save({ accent: node.dataset.accent });
    for (const [id, key] of Object.entries(options)) {
      const toggle = $("#" + id);
      toggle.onchange = () => save({ [key]: toggle.checked }, false);
    }
    const input = $("#optPlaytimeHours");
    input.onchange = () => save({ playtime_hours: hours(input.value) }, false);
    $("#openFolder").onclick = () => api("open_data_folder");
    $("#clearHistory").onclick = async () => {
      const response = await api("clear_history");
      if (!response.ok) return toast(t("toast.saveFailed"), response.message, "err");
      ctx.library.setRecents([]);
      toast(t("toast.historyCleared"));
    };
  }
  return { render, save, bind };
}
