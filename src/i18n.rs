use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    Fr,
}

impl Lang {
    pub fn label(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Fr => "Français",
        }
    }

    pub fn title(self) -> &'static str {
        tr(self, K::WindowTitle)
    }
}

macro_rules! strings {
    ($($key:ident => ($en:expr, $fr:expr)),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum K {
            $($key),*
        }

        pub fn tr(lang: Lang, key: K) -> &'static str {
            match key {
                $(K::$key => match lang {
                    Lang::En => $en,
                    Lang::Fr => $fr,
                },)*
            }
        }
    };
}

strings! {
    WindowTitle => (
        "Vigie — automatic screen-change capture",
        "Vigie — capture automatique des changements d'écran"
    ),

    // Status
    StatusStopped => ("Stopped", "Arrêté"),
    StatusWatching => ("Watching", "Surveillance active"),
    StatusConfirming => ("Change detected…", "Changement en cours…"),
    StatusError => ("Capture error", "Erreur de capture"),

    // Top bar
    BtnStart => ("▶  Start", "▶  Démarrer"),
    BtnStop => ("■  Stop", "■  Arrêter"),
    BtnCaptureNow => ("Capture now", "Capturer maintenant"),
    HoverCaptureNow => (
        "Save the current view immediately, without waiting for a change.",
        "Enregistre la vue actuelle immédiatement, sans attendre un changement."
    ),
    BtnRefreshPreview => ("Refresh preview", "Actualiser l'aperçu"),
    LanguageLabel => ("Language", "Langue"),

    // Settings
    SettingsTitle => ("Settings", "Réglages"),
    MonitorLabel => ("Screen to watch", "Écran à surveiller"),
    NoScreen => ("No screen", "Aucun écran"),
    BtnRefreshMonitors => ("Refresh screen list", "Actualiser la liste des écrans"),
    OutputLabel => ("Output folder", "Dossier de sortie"),
    PickFolder => ("Choose a folder", "Choisir un dossier"),
    BtnOpenFolder => ("Open folder", "Ouvrir le dossier"),
    DetectionTitle => ("Detection", "Détection"),
    SliderSensitivity => ("Sensitivity", "Sensibilité"),
    HoverSensitivity => (
        "Share of the area that must change for a new image to be detected. Lower = more sensitive. \
         0.5–1% ignores mouse movement very well.",
        "Part de la zone qui doit changer pour considérer qu'il y a une nouvelle image. \
         Plus bas = plus sensible. 0,5 à 1 % ignore très bien le passage de la souris."
    ),
    SliderConfirm => ("Confirmation", "Confirmation"),
    HoverConfirm => (
        "How long the new image must stay identical before it is saved. Ignores transitions and \
         passing animations.",
        "Durée pendant laquelle la nouvelle image doit rester identique avant d'être enregistrée. \
         Ignore les transitions et les animations passagères."
    ),
    SliderInterval => ("Min. interval", "Intervalle min."),
    HoverInterval => (
        "Minimum time between two saved captures.",
        "Temps minimum entre deux captures enregistrées."
    ),
    SliderMargin => ("Ignored margin", "Marge ignorée"),
    HoverMargin => (
        "Ignores a strip on each side of the area during analysis (animated border, blinking \
         caret…). The saved capture stays complete.",
        "Ignore une bande de chaque côté de la zone pour l'analyse (bordure animée, curseur \
         clignotant…). La capture enregistrée reste complète."
    ),
    ChkSaveOnStart => (
        "Save the current view on start",
        "Enregistrer la vue actuelle au démarrage"
    ),
    ChkMinimizeOnStart => (
        "Minimize the window on start",
        "Réduire la fenêtre au démarrage"
    ),
    HoverMinimize => (
        "Watching continues while minimized: restore from the taskbar to stop.",
        "La surveillance continue fenêtre réduite : rouvre-la depuis la barre des tâches pour l'arrêter."
    ),
    HelpHeader => ("How it works", "Comment ça marche"),
    HelpBody => (
        "1. Draw a rectangle on the screen preview (the slide area).\n\
         2. Choose the output folder.\n\
         3. Start: the app compares the area 4 times per second.\n\
         4. A new image is saved only if it stays stable for the confirmation delay. Moving the \
         mouse or a passing animation triggers nothing.\n\
         5. You can minimize the window: watching continues.",
        "1. Dessine un rectangle sur l'aperçu de l'écran (la zone de la slide).\n\
         2. Choisis le dossier de sortie.\n\
         3. Démarrer : l'app compare la zone 4 fois par seconde.\n\
         4. Une nouvelle image n'est enregistrée que si elle reste stable pendant le délai de \
         confirmation. Un simple mouvement de souris ou une animation ne déclenche donc rien.\n\
         5. Tu peux minimiser la fenêtre : la surveillance continue."
    ),

    // Zone selection
    ZoneTitle => ("1. Area to watch", "1. Zone à surveiller"),
    BtnClearZone => ("Clear area", "Effacer la zone"),
    ZoneHint => (
        "Drag on the preview to frame the slide. Right-click to clear.",
        "Glisse la souris sur l'aperçu pour encadrer la slide. Clic droit : effacer."
    ),
    PreviewUnavailable => (
        "Preview unavailable — click “Refresh preview”",
        "Aperçu indisponible — clique sur « Actualiser l'aperçu »"
    ),
    ZoneInfo => (
        "Area: {w} × {h} px — position ({x}, {y}) on {monitor}",
        "Zone : {w} × {h} px — position ({x}, {y}) sur {monitor}"
    ),
    NoZone => ("No area defined.", "Aucune zone définie."),

    // Live watch
    LiveTitle => ("2. Watching", "2. Surveillance"),
    PhaseStopped => ("Watching stopped", "Surveillance arrêtée"),
    PhaseSaved => ("Capture saved", "Capture enregistrée"),
    PhaseWaiting => (
        "Waiting for a new image…",
        "En attente d'une nouvelle image…"
    ),
    PhaseConfirming => (
        "New image detected, confirming…",
        "Nouvelle image détectée, confirmation…"
    ),
    PhaseIdle => ("Idle", "En attente"),
    PhaseError => ("Capture error", "Erreur de capture"),
    ZonePx => ("· area {w}×{h} px", "· zone {w}×{h} px"),
    DiffText => (
        "difference {ratio} % / threshold {thr} %",
        "différence {ratio} % / seuil {thr} %"
    ),
    ConfirmText => ("confirmation {stable}/{needed}", "confirmation {stable}/{needed}"),
    LastCapture => (
        "Last capture: {name}   ({count})",
        "Dernière capture : {name}   ({count})"
    ),
    EmptyLive => (
        "No image yet. Start watching to see the area live.",
        "Aucune image pour l'instant. Démarre la surveillance pour voir la zone en direct."
    ),
    RecentCaptures => ("Recent captures", "Dernières captures"),
    BtnShow => ("Show", "Afficher"),
    OverlapWarning => (
        "⚠ This window overlaps the area: it will appear in captures and prevent the image from \
         stabilizing. Minimize the window (or enable “Minimize on start”).",
        "⚠ Cette fenêtre chevauche la zone : elle apparaît dans les captures et empêche l'image \
         de se stabiliser. Réduis la fenêtre (ou coche « Réduire au démarrage »)."
    ),

    // Configuration issues
    IssueNoMonitor => ("No screen detected.", "Aucun écran détecté."),
    IssueNoRegion => (
        "Draw the area to watch on the preview first.",
        "Dessine d'abord la zone à surveiller sur l'aperçu."
    ),
    IssueZoneSmall => (
        "The selected area is too small.",
        "La zone sélectionnée est trop petite."
    ),
    IssueNoOutputDir => ("Choose an output folder.", "Choisis un dossier de sortie."),

    // Worker problems
    ProblemNoScreen => ("No screen selected.", "Aucun écran sélectionné."),
    ProblemScreen => ("Screen unavailable", "Écran indisponible"),
    ProblemCapture => ("Capture failed", "Échec de la capture"),
    ProblemPreview => ("Preview failed", "Aperçu impossible"),
    ProblemSave => ("Saving failed", "Échec de l'enregistrement"),
}
