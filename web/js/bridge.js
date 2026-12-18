// Responses have independent IDs because catalogue and accessibility calls can finish out of order.
window.orbs = (() => {
  let sequence = 0;
  const pending = new Map();
  function call(method, ...args) {
    return new Promise((resolve) => {
      const id = ++sequence;
      const timer = setTimeout(() => {
        pending.delete(id);
        resolve({ ok: false, code: "timeout" });
      }, 30000);
      pending.set(id, { resolve, timer });
      try {
        window.ipc.postMessage(JSON.stringify({ id, method, args }));
      } catch (error) {
        reply(id, { ok: false, code: "no_api", message: String(error) });
      }
    });
  }
  function reply(id, value) {
    const entry = pending.get(id);
    if (!entry) return;
    clearTimeout(entry.timer);
    pending.delete(id);
    entry.resolve(value);
  }
  return { call, reply };
})();
