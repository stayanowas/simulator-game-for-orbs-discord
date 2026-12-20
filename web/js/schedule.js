// Les champs n’envoient qu’un choix, durée OU heure locale. La date effective
// relève de Rust, notamment lors du changement d’heure et au passage de minuit.
const pad = n => String(n).padStart(2, "0");

export function clock(date) {
  return [date.getHours(), date.getMinutes()].map(pad).join(":");
}

export function elapsed(seconds) {
  const total = Math.max(0, Math.floor(Number(seconds) || 0));
  const parts = [pad(Math.floor(total / 60) % 60), pad(total % 60)];
  if (total >= 3600) parts.unshift(Math.floor(total / 3600));
  return parts.join(":");
}

export function deadlineLabel(date, t) {
  const today = date.toDateString() === new Date().toDateString();
  return t(today ? "timer.today" : "timer.tomorrow", { time: clock(date) });
}

// Trois emplacements utilisent le même sélecteur. Dans un éditeur de session
// active, un bouton distinct permet de retirer une échéance.
export function schedule({ $, t }, prefix, initial = {}) {
  const editing = prefix === "s";
  const minimum = editing ? 1 : 0;
  const node = suffix => $("#" + prefix + suffix);
  const label = (tag, key) => `<${tag} data-i18n="timer.${key}">${t("timer." + key)}</${tag.split(" ")[0]}>`;
  node("Schedule").innerHTML = `<div class="schedule field">
    ${editing ? "" : label('span class="field-label"', "title")}
    <div class="schedule-line">
      <div class="segmented">
        ${label(`button type="button" id="${prefix}ModeIn"`, "in")}
        ${label(`button type="button" id="${prefix}ModeAt"`, "at")}
      </div>
      <label id="${prefix}MinutesField" class="minutes-field">
        <input id="${prefix}Duration" type="number" min="${minimum}" max="1440" step="1" required>
        <span>min</span>
      </label>
      <input id="${prefix}StopAt" type="time" step="60" required>
    </div>
    <span class="field-hint" id="${prefix}TimerHint" aria-live="polite"></span>
  </div>`;
  const duration = node("Duration");
  const time = node("StopAt");
  const minButton = node("ModeIn");
  const atButton = node("ModeAt");

  function value() {
    if (duration.disabled) {
      return /^(?:[01]\d|2[0-3]):[0-5]\d$/.test(time.value)
        ? { durationMinutes: 0, stopAt: time.value } : null;
    }
    const minutes = Number(duration.value);
    return duration.value !== "" && Number.isInteger(minutes) && minutes >= minimum && minutes <= 1440
      ? { durationMinutes: minutes } : null;
  }

  function hint() {
    const current = value();
    const now = new Date();
    if (!current) return t(duration.disabled && !time.value ? "timer.time" : "timer.invalid");
    if (current.stopAt) {
      return t(current.stopAt > clock(now) ? "timer.today" : "timer.tomorrow", { time: current.stopAt });
    }
    if (!current.durationMinutes) return t("timer.none");
    return deadlineLabel(new Date(now.getTime() + current.durationMinutes * 60_000), t);
  }

  function refresh() {
    duration.setAttribute("aria-label", t("timer.minutes"));
    time.setAttribute("aria-label", t("timer.time"));
    node("TimerHint").textContent = hint();
  }

  function mode(byClock) {
    if (byClock && !time.value) time.value = clock(new Date(Date.now() + 15 * 60_000));
    duration.disabled = byClock;
    time.disabled = !byClock;
    time.classList.toggle("hidden", !byClock);
    node("MinutesField").classList.toggle("hidden", byClock);
    for (const [button, selected] of [[atButton, byClock], [minButton, !byClock]]) {
      button.classList.toggle("active", selected);
      button.setAttribute("aria-pressed", String(selected));
    }
    duration.setCustomValidity("");
    time.setCustomValidity("");
    refresh();
  }

  function set(options) {
    duration.value = String(Number(options.durationMinutes) || (editing ? 15 : 0));
    time.value = options.stopAt || "";
    mode(!!time.value);
  }

  function read() {
    const input = duration.disabled ? time : duration;
    const selected = value();
    input.setCustomValidity(selected ? "" : t("timer.invalid"));
    return input.reportValidity() ? selected : null;
  }

  minButton.onclick = () => mode(false);
  atButton.onclick = () => mode(true);
  for (const input of [time, duration]) {
    input.oninput = () => {
      input.setCustomValidity("");
      refresh();
    };
  }
  set(initial);
  return { read, set, refresh };
}
