//! Navigation locale uniquement. Les modules sont connus à la compilation,
//! aucun chemin demandé par la page ne sert à ouvrir un fichier utilisateur.
use std::borrow::Cow;
use wry::http::Response;

type Asset = (&'static str, &'static [u8]);
const MODULES: &[Asset] = include!(concat!(env!("OUT_DIR"), "/scripts.rs"));
const POLICY: &str = concat!(
    "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; ",
    "img-src 'self' data: blob: https://cdn.discordapp.com https://cdn.cloudflare.steamstatic.com https://shared.fastly.steamstatic.com; ",
    "object-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none'"
);

fn lookup(path: &str) -> Option<Asset> {
    let file: Asset = match path {
        "/" | "/index.html" => (
            "text/html; charset=utf-8",
            include_bytes!(concat!(env!("OUT_DIR"), "/index.html")),
        ),
        "/css/style.css" => (
            "text/css; charset=utf-8",
            include_bytes!(concat!(env!("OUT_DIR"), "/orbs.css")),
        ),
        "/assets/orbs-logo.png" => (
            "image/png",
            include_bytes!("../../web/assets/orbs-logo.png"),
        ),
        "/favicon.ico" => ("image/x-icon", include_bytes!("../../web/assets/orbs.ico")),
        route => {
            let (_, body) = MODULES.iter().find(|(name, _)| *name == route)?;
            ("text/javascript; charset=utf-8", body)
        }
    };
    Some(file)
}

pub fn serve(path: &str) -> Response<Cow<'static, [u8]>> {
    let asset = lookup(path);
    let status = if asset.is_some() { 200 } else { 404 };
    let (kind, bytes) = asset.unwrap_or(("text/plain", &[]));
    Response::builder()
        .status(status)
        .header("Content-Type", kind)
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", POLICY)
        .header("Cache-Control", "no-store")
        .body(Cow::Borrowed(bytes))
        .expect("En-têtes HTTP constants")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes_are_static() {
        for name in [
            "/",
            "/js/app.js",
            "/css/style.css",
            "/assets/orbs-logo.png",
            "/favicon.ico",
        ] {
            let reply = serve(name);
            assert_eq!(reply.status(), 200);
            assert!(!reply.body().is_empty());
        }
        for name in [
            "/js/../main.rs",
            "/settings.json",
            "/../LICENSE",
            "/js/app.js.bak",
        ] {
            assert_eq!(serve(name).status(), 404);
        }
    }
}
