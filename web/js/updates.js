export function updates(ctx) {
  const { $, api, host, state, doc, t, toast } = ctx;
  const status = $("#updateStatus"), check = $("#checkRelease"), install = $("#getRelease");
  const progress = $("#downloadProgress"), track = $("#track"), history = $("#notes");
  let offer, busy = false, downloaded = false, checked = false;
  track.value = state.settings.beta ? "beta" : "stable";
  const label = key => t("update." + key);
  function message(key, suffix = "") {
    status.dataset.i18n = "update." + key;
    status.textContent = label(key) + suffix;
  }
  function lock(value) {
    busy = check.disabled = install.disabled = track.disabled = value;
  }
  function button() {
    install.classList.toggle("hidden", !offer);
    install.textContent = label(downloaded ? "install" : "download") + " " + (offer || "");
  }
  function log(rows) {
    history.replaceChildren();
    for (const entry of rows) {
      const title = doc.createElement("h4"), notes = doc.createElement("p");
      title.textContent = entry.tag;
      notes.textContent = entry.notes;
      history.append(title, notes);
    }
  }
  async function scan(automatic = false) {
    if (busy) return;
    lock(true);
    message("looking");
    try {
      const result = await api("updates", !!state.settings.beta);
      checked = true;
      downloaded = false;
      offer = result.ok ? result.tag : null;
      button();
      if (!result.ok) return message("error");
      log(result.history);
      message(offer ? "available" : "current");
      if (offer && automatic) {
        toast(label("available"), offer, "info");
        const notice = $("#releaseNotice");
        notice.textContent = "↑ Orbs " + offer;
        notice.classList.remove("hidden");
      } else $("#releaseNotice").classList.add("hidden");
    } finally { lock(false); }
  }
  $("#releaseNotice").onclick = () => ctx.navigate("settings");
  check.onclick = () => scan();
  track.onchange = async () => {
    const beta = track.value === "beta";
    lock(true);
    const result = await ctx.settings.save({beta});
    lock(false);
    track.value = state.settings.beta ? "beta" : "stable";
    if (result.ok) scan();
  };
  $("#changes").ontoggle = e => { if (e.target.open && !checked) scan(); };
  host.orbsProgress = percent => {
    progress.value = percent;
    status.textContent = label("download") + " · " + percent + " %";
  };
  install.onclick = async () => {
    if (!offer || busy) return;
    if (downloaded && (state.running || state.runningGames.length)) return message("active");
    lock(true);
    try {
      if (!downloaded) {
        progress.value = 0;
        progress.classList.remove("hidden");
        message("download");
        const result = await api("download", offer);
        progress.classList.add("hidden");
        downloaded = !!result.ok;
        message(downloaded ? "verified" : "failed");
      } else {
        message("install");
        const result = await api("apply_update", offer);
        if (!result.ok) { downloaded = false; message("failed"); }
      }
      button();
    } finally { lock(false); }
  };
  ctx.updateLabels = button;
  api("healthy").then(result => {
    if (result.recovery) toast(label("restored"), "", "err");
  });
  const auto = () => {
    if (state.settings.auto_update_check !== false && !downloaded && !busy) scan(true);
  };
  host.setTimeout(() => { if (!checked) auto(); }, 2000);
  host.setInterval(auto, 6 * 60 * 60 * 1000);
}
