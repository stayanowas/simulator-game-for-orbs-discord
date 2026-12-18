// Ce fichier relie l’interface JavaScript au programme Rust. Le message envoyé
// par call() arrive dans src/main.rs, qui confie la plupart des commandes à src/bridge.rs.
window.orbs = (() => {
  let sequence = 0;
  // Une recherche peut finir avant une lecture des quêtes lancée plus tôt.
  // Chaque numéro associe une réponse à la fonction qui attend son résultat.
  const pending = new Map();
  function call(method, ...args) {
    return new Promise((resolve) => {
      const id = ++sequence;
      // Après 30 secondes, l’interface cesse d’attendre. Le travail côté Rust
      // peut continuer, mais sa réponse tardive sera ignorée.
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
  // Quand Rust appelle window.orbs.reply, resolve reprend l’exécution
  // du code qui attendait le résultat avec await.
  function reply(id, value) {
    const entry = pending.get(id);
    if (!entry) return;
    clearTimeout(entry.timer);
    pending.delete(id);
    entry.resolve(value);
  }
  return { call, reply };
})();
