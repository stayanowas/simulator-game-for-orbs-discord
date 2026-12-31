// Une seule image par profil WebView2. Elle reste dans IndexedDB sur ce PC.
// Le catalogue, Discord et la passerelle Rust ne reçoivent ni chemin ni image.
import { guard } from "./ui.js";

const STORE = "appearance";
const KEY = "background";
const SIGNATURE = [137, 80, 78, 71, 13, 10, 26, 10];

// Attendre la fin de la transaction avant d'afficher le nouveau fond.
// Si le stockage échoue, l'ancien fond et son aperçu restent en place.
export function storage(database) {
  function transaction(write, operation) {
    return new Promise((resolve, reject) => {
      const open = database.open("orbs-preferences", 1);
      open.onupgradeneeded = () => open.result.createObjectStore(STORE);
      open.onerror = () => reject(open.error);
      open.onsuccess = () => {
        const db = open.result;
        try {
          const tx = db.transaction(STORE, write ? "readwrite" : "readonly");
          const request = operation(tx.objectStore(STORE));
          tx.oncomplete = () => { db.close(); resolve(request.result); };
          tx.onabort = () => { db.close(); reject(tx.error); };
        } catch (error) {
          db.close();
          reject(error);
        }
      };
    });
  }
  return {
    read: () => transaction(false, table => table.get(KEY)),
    save: image => transaction(true, table => image ? table.put(image, KEY) : table.delete(KEY))
  };
}

// Une extension modifiée ne suffit pas. Vérifier la signature et les dimensions
// avant le décodage complet pour éviter une allocation excessive en mémoire.
export async function inspectPng(image) {
  if (!image || image.size < 45) return "wallpaper.invalid";
  if (image.size > 32 * 1024 * 1024) return "wallpaper.large";
  const header = new DataView(await image.slice(0, 24).arrayBuffer());
  if (SIGNATURE.some((v, i) => header.getUint8(i) !== v) ||
      header.getUint32(8) !== 13 || header.getUint32(12) !== 0x49484452) return "wallpaper.invalid";
  const width = header.getUint32(16);
  const height = header.getUint32(20);
  if (!width || !height) return "wallpaper.invalid";
  if (width * height > 40_000_000) return "wallpaper.large";
  return null;
}

export function mountWallpaper(ctx, cache = storage(ctx.host.indexedDB)) {
  const { $, host, doc, t, toast } = ctx;
  const input = $("#wallpaperFile");
  const pick = $("#wallpaperPick");
  const reset = $("#wallpaperReset");
  const preview = $("#wallpaperPreview");
  const caption = $("#wallpaperCaption");
  let current;

  function show(url) {
    const previous = current;
    current = url;
    const background = url ? 'url("' + url + '")' : "";
    $("#appWallpaper").style.backgroundImage = background;
    preview.style.backgroundImage = background;
    doc.documentElement.classList.toggle("has-wallpaper", !!url);
    preview.classList.toggle("hidden", !url);
    reset.classList.toggle("hidden", !url);
    caption.dataset.i18n = url ? "wallpaper.replace" : "wallpaper.choose";
    caption.textContent = t(caption.dataset.i18n);
    if (previous) host.URL.revokeObjectURL(previous);
  }

  async function apply(file, persist) {
    let candidate;
    let problem = persist ? "wallpaper.invalid" : "wallpaper.read";
    try {
      let image = null;
      if (file) {
        const other = ["image/jpeg","image/webp"].includes(file.type);
        const issue = other ? (file.size > 16*1024*1024 ? "wallpaper.large" : null) : await inspectPng(file);
        if (issue) return toast(t(issue), "", "err");
        // Détacher les octets du fichier original. Le fond survit à son déplacement.
        image = persist ? new Blob([await file.arrayBuffer()], { type: file.type || "image/png" }) : file;
        candidate = host.URL.createObjectURL(image);
        const decoder = new host.Image();
        decoder.src = candidate;
        await decoder.decode();
        if (other && decoder.naturalWidth * decoder.naturalHeight > 24000000) return toast(t('wallpaper.large'), '', 'err');
      }
      if (persist) {
        problem = "wallpaper.storage";
        await cache.save(image);
      }
      show(candidate);
      candidate = null;
      if (persist) toast(t(file ? "wallpaper.saved" : "wallpaper.restored"));
    } catch {
      toast(t(problem), "", "err");
    } finally {
      if (candidate) host.URL.revokeObjectURL(candidate);
    }
  }

  const run = guard(() => [pick, reset], async (mode, file) => {
    if (mode === "load") {
      try {
        const saved = await cache.read();
        if (saved) await apply(saved, false);
      } catch {
        toast(t("wallpaper.read"), "", "err");
      }
    } else await apply(file, true);
  });
  pick.onclick = () => input.click();
  reset.onclick = () => run("reset", null);
  input.onchange = () => {
    const file = input.files?.[0];
    input.value = "";
    if (file) return run("save", file);
  };
  ctx.wall = enabled => enabled ? run("load") : show(null);
  return ctx.wall(!ctx.state?.settings.eco);
}
