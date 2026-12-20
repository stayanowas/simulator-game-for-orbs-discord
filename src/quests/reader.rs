//! Instantané local des libellés accessibles de la fenêtre Quêtes.
//! Aucun contrôle n’est activé. Aucun texte n’est écrit dans les journaux.

use crate::rpc::discord_processes;
use regex::Regex;
use std::{marker::PhantomData, sync::LazyLock};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::{
            Accessibility::{
                AutomationElementMode_None, CUIAutomation8, IUIAutomation2, IUIAutomationElement,
                TreeScope_Descendants, UIA_ControlTypePropertyId, UIA_EditControlTypeId,
                UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_NamePropertyId,
            },
            WindowsAndMessaging::{
                EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            },
        },
    },
    core::{BOOL, Result as WindowsResult},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Problem {
    NotRunning,
    WrongPage,
    Minimized,
    Inaccessible,
}

impl Problem {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::NotRunning => "discord_window_not_found",
            Self::WrongPage => "quest_home_not_visible",
            Self::Minimized => "quest_window_minimized",
            Self::Inaccessible => "uia_unavailable",
        }
    }
}

fn quest_page(title: &str) -> bool {
    static PAGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix)
        ^ (?:\(\d+\)\s*)?
        (?:discord\s*[-–—|]\s*)?
        (?: quêtes(?:\s+discord)? | (?:discord\s+)?quests | quest\s+home | accueil\s+des\s+quêtes )
        (?:\s*[-–—|]\s*discord)? $
    ",
        )
        .unwrap()
    });
    PAGE.is_match(title.trim())
}

#[derive(Clone, Copy)]
struct Window {
    handle: HWND,
    owner: u32,
}

impl Window {
    /// Le rappel Windows ne recherche que les processus attendus. La liste
    /// de fenêtres ne contient aucun titre des autres applications.
    fn list(pids: &[u32]) -> Result<Vec<Self>, Problem> {
        struct Search<'a> {
            pids: &'a [u32],
            found: Vec<Window>,
        }
        unsafe extern "system" fn visit(handle: HWND, data: LPARAM) -> BOOL {
            // SAFETY: ce pointeur est valide durant tout l’appel synchrone à EnumWindows.
            let search = unsafe { &mut *(data.0 as *mut Search<'_>) };
            let mut owner = 0;
            // SAFETY: owner est une variable locale réservée à cette lecture.
            unsafe { GetWindowThreadProcessId(handle, Some(&mut owner)) };
            if search.pids.contains(&owner) {
                search.found.push(Window { handle, owner });
            }
            BOOL(1)
        }
        let mut search = Search {
            pids,
            found: Vec::new(),
        };
        let data = LPARAM(std::ptr::from_mut(&mut search) as isize);
        // SAFETY: search ne bouge pas avant le retour du dernier appel à visit.
        unsafe { EnumWindows(Some(visit), data) }.map_err(|_| Problem::Inaccessible)?;
        Ok(search.found)
    }

    fn check(&self) -> Result<(), Problem> {
        let mut owner = 0;
        let mut title = [0; 256];
        // SAFETY: HWND est emprunté. Ces API acceptent une fenêtre déjà fermée
        // et copient leurs résultats dans les tampons locaux owner et title.
        let count = unsafe {
            GetWindowThreadProcessId(self.handle, Some(&mut owner));
            if owner != self.owner || !IsWindowVisible(self.handle).as_bool() {
                return Err(Problem::WrongPage);
            }
            GetWindowTextW(self.handle, &mut title)
        };
        if count <= 0 || !quest_page(&String::from_utf16_lossy(&title[..count as usize])) {
            return Err(Problem::WrongPage);
        }
        // SAFETY: consultation de l’état sans agir sur la fenêtre.
        if unsafe { IsIconic(self.handle) }.as_bool() {
            return Err(Problem::Minimized);
        }
        Ok(())
    }

    fn select() -> Result<Self, Problem> {
        let pids = discord_processes();
        if pids.is_empty() {
            return Err(Problem::NotRunning);
        }
        let mut issue = Problem::WrongPage;
        for window in Self::list(&pids)? {
            match window.check() {
                Ok(()) => return Ok(window),
                Err(Problem::Minimized) => issue = Problem::Minimized,
                Err(_) => (),
            }
        }
        Err(issue)
    }
}

/// COM se libère sur le fil qui l’a initialisé, même en cas d’erreur.
/// Le pointeur fictif rend la garde non transférable à un autre fil.
struct Apartment(PhantomData<*mut ()>);

impl Apartment {
    fn enter() -> WindowsResult<Self> {
        // SAFETY: le lecteur s’exécute sur un fil de travail. S_OK et S_FALSE
        // demandent tous les deux un appel à CoUninitialize dans Drop.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: seule la création réussie de la garde permet d’arriver ici.
        unsafe { CoUninitialize() };
    }
}

fn public_label(node: &IUIAutomationElement) -> Option<String> {
    // SAFETY: l’élément et son cache sont encore vivants sur le fil COM.
    // En l’absence d’une des propriétés de visibilité, écarter ce libellé.
    let label = unsafe {
        if node.CachedIsOffscreen().ok()?.as_bool()
            || node.CachedIsPassword().ok()?.as_bool()
            || node.CachedControlType().ok()? == UIA_EditControlTypeId
        {
            return None;
        }
        node.CachedName().ok()?
    };
    if label.is_empty() || label.len() > 2048 {
        return None;
    }
    let text = label
        .to_string()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}

fn cached_labels(window: &Window) -> WindowsResult<Vec<String>> {
    let _apartment = Apartment::enter()?;
    // SAFETY: les interfaces COM sont créées et détruites à l’intérieur de
    // cette fonction, donc avant la libération de la garde locale.
    unsafe {
        let service: IUIAutomation2 =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        service.SetConnectionTimeout(2500)?;
        service.SetTransactionTimeout(6000)?;
        let scope = service.ElementFromHandle(window.handle)?;
        // La vue brute contient les liens de jeu que Discord place parfois
        // entre deux fragments de texte. Une seule requête récupère l’ensemble.
        let raw = service.RawViewCondition()?;
        let cache = service.CreateCacheRequest()?;
        cache.SetTreeFilter(&raw)?;
        cache.SetAutomationElementMode(AutomationElementMode_None)?;
        cache.AddProperty(UIA_ControlTypePropertyId)?;
        cache.AddProperty(UIA_IsPasswordPropertyId)?;
        cache.AddProperty(UIA_IsOffscreenPropertyId)?;
        cache.AddProperty(UIA_NamePropertyId)?;
        let nodes = scope.FindAllBuildCache(TreeScope_Descendants, &raw, &cache)?;
        let mut labels: Vec<_> = (0..nodes.Length()?)
            .filter_map(|index| public_label(&nodes.GetElement(index).ok()?))
            .collect();
        labels.dedup();
        Ok(labels)
    }
}

pub(super) fn read() -> Result<Vec<String>, Problem> {
    let window = Window::select()?;
    let result = cached_labels(&window);
    // L’utilisateur a pu changer d’onglet ou la fenêtre a pu être remplacée.
    window.check()?;
    result.map_err(|_| Problem::Inaccessible)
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
            "Accueil des quêtes",
            "Discord Quests",
        ] {
            assert!(quest_page(title), "{title}");
        }
        for title in [
            "#quêtes | autre page - Discord",
            "Messages privés - Discord",
            "Discord",
            "Quêtes de groupe",
            "Autre | Discord Quests",
            "Discord | Salon Quêtes",
        ] {
            assert!(!quest_page(title), "{title}");
        }
    }
}
