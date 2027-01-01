// Une seule frontière IPC. Rust renvoie un identifiant et des données JSON.
// Les réponses peuvent arriver dans le désordre, y compris après expiration.
export function connect(host, timeout = 30_000) {
  const waiting = new Map();
  let next = 1;

  function reply(id, value) {
    const complete = waiting.get(id);
    if (!complete) return;
    waiting.delete(id);
    complete(value);
  }

  function call(method, ...args) {
    const id = next++;
    return new Promise(resolve => {
      const expiration = host.setTimeout(() => reply(id, { ok: false, code: "timeout" }), method === "download" ? 420_000 : timeout);
      waiting.set(id, result => {
        host.clearTimeout(expiration);
        resolve(result ?? { ok: false, code: "invalid_response" });
      });
      try {
        host.ipc.postMessage(JSON.stringify({ id, method, args }));
      } catch {
        reply(id, { ok: false, code: "no_api" });
      }
    });
  }

  // Le moteur natif n'a besoin que de la fonction de réponse.
  host.orbs = Object.freeze({ reply });
  return call;
}
