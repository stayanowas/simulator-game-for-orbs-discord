//! Lecture locale de l’onglet Quêtes avec le service d’accessibilité Windows.
//! Les autres pages de Discord restent en dehors de la recherche.
use crate::rpc::discord_processes;
use regex::Regex;
use std::sync::LazyLock;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::{
            Accessibility::{
                AutomationElementMode_None, CUIAutomation8, IUIAutomation2, TreeScope_Descendants,
                UIA_ControlTypePropertyId, UIA_EditControlTypeId, UIA_IsOffscreenPropertyId,
                UIA_IsPasswordPropertyId, UIA_NamePropertyId,
            },
            WindowsAndMessaging::{
                EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            },
        },
    },
    core::{BOOL, Result as WinResult},
};

const FAILED: &str = "uia_unavailable";

fn quest_page(title: &str) -> bool {
    static PAGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:\(\d+\)\s*)?(?:discord\s*[-–—|]\s*)?(?:quêtes(?: discord)?|quests|discord quests|quest home|accueil des quêtes)(?:\s*[-–—|]\s*discord)?$").unwrap()
    });
    PAGE.is_match(title.trim())
}

fn is_quest_window(window: HWND, pids: &[u32]) -> bool {
    let mut pid = 0;
    let mut title = [0; 256];
    // SAFETY: ces appels copient uniquement l’identifiant et le titre dans
    // les deux tampons locaux. La fenêtre peut avoir été fermée entre-temps.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        if !pids.contains(&pid) || !IsWindowVisible(window).as_bool() {
            return false;
        }
        let count = GetWindowTextW(window, &mut title);
        count > 0 && quest_page(&String::from_utf16_lossy(&title[..count as usize]))
    }
}

fn minimized(window: HWND) -> bool {
    // SAFETY: IsIconic consulte uniquement l’état de cette fenêtre.
    unsafe { IsIconic(window).as_bool() }
}

fn quest_window(pids: &[u32]) -> Result<HWND, &'static str> {
    unsafe extern "system" fn collect(window: HWND, param: LPARAM) -> BOOL {
        // SAFETY: EnumWindows appelle cette fonction de façon synchrone et
        // lui transmet l’adresse de la liste créée juste en dessous.
        unsafe { &mut *(param.0 as *mut Vec<HWND>) }.push(window);
        BOOL(1)
    }
    let mut windows = Vec::<HWND>::new();
    let param = LPARAM(std::ptr::from_mut(&mut windows) as isize);
    // SAFETY: windows reste disponible pendant toute l’énumération.
    unsafe { EnumWindows(Some(collect), param) }.map_err(|_| FAILED)?;
    let mut reason = "quest_home_not_visible";
    for window in windows.into_iter().filter(|&w| is_quest_window(w, pids)) {
        if !minimized(window) {
            return Ok(window);
        }
        reason = "quest_window_minimized";
    }
    Err(reason)
}

/// Discord affiche les onglets de navigation avant les cartes. Le titre de la
/// fenêtre identifie déjà la page, donc « Boutique » ou « Nitro » dans le menu
/// ne doit pas interrompre la lecture avant la première consigne.
fn visible_text(window: HWND) -> WinResult<Vec<String>> {
    // SAFETY: cette fonction s’exécute sur le fil qui a initialisé COM. Les
    // interfaces d’accessibilité sont libérées avant le retour de la fonction.
    unsafe {
        let automation: IUIAutomation2 =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        automation.SetConnectionTimeout(2500)?;
        automation.SetTransactionTimeout(6000)?;
        let root = automation.ElementFromHandle(window)?;
        let filter = automation.RawViewCondition()?;
        let cache = automation.CreateCacheRequest()?;
        // Récupérer toutes les propriétés en une fois évite des milliers
        // d’allers-retours entre Orbs et Discord lorsque le menu est long.
        cache.SetAutomationElementMode(AutomationElementMode_None)?;
        cache.SetTreeFilter(&filter)?;
        for property in [
            UIA_NamePropertyId,
            UIA_ControlTypePropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_IsPasswordPropertyId,
        ] {
            cache.AddProperty(property)?;
        }
        let nodes = root.FindAllBuildCache(TreeScope_Descendants, &filter, &cache)?;
        let mut lines = Vec::<String>::new();
        for index in 0..nodes.Length()? {
            let Ok(node) = nodes.GetElement(index) else {
                continue;
            };
            if !matches!(node.CachedIsOffscreen(), Ok(flag) if !flag.as_bool())
                || !matches!(node.CachedIsPassword(), Ok(flag) if !flag.as_bool())
                || !matches!(node.CachedControlType(), Ok(kind) if kind != UIA_EditControlTypeId)
            {
                continue;
            }
            let Ok(label) = node.CachedName() else {
                continue;
            };
            if label.is_empty() || label.len() > 2048 {
                continue;
            }
            let text = label
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !text.is_empty() && lines.last() != Some(&text) {
                lines.push(text);
            }
        }
        Ok(lines)
    }
}

/// La lecture tourne déjà sur un fil distinct dans main.rs. Une nouvelle
/// vérification évite d’afficher un résultat si la personne change de page.
pub(super) fn labels() -> Result<Vec<String>, &'static str> {
    let pids = discord_processes();
    if pids.is_empty() {
        return Err("discord_window_not_found");
    }
    let window = quest_window(&pids)?;
    // SAFETY: les appels à COM restent sur ce fil et chaque initialisation
    // réussie possède un appel de fermeture, même en cas d’erreur de lecture.
    let result = unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| FAILED)?;
        let result = visible_text(window);
        CoUninitialize();
        result
    };
    if !is_quest_window(window, &pids) {
        return Err("quest_home_not_visible");
    }
    if minimized(window) {
        return Err("quest_window_minimized");
    }
    result.map_err(|_| FAILED)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_quest_window_is_read() {
        for title in [
            "Quêtes - Discord",
            "Discord | Quests",
            "(2) Quêtes — Discord",
            "Quest Home",
        ] {
            assert!(quest_page(title), "{title}");
        }
        for title in [
            "#quêtes | autre page - Discord",
            "Messages privés - Discord",
            "Discord",
            "Quêtes de groupe",
        ] {
            assert!(!quest_page(title), "{title}");
        }
    }
}
