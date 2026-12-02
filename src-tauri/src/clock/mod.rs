//! Horloge du bureau : texte (jour, heure, date) dessiné par mpv au-dessus de la vidéo.
//!
//! Aucune fenêtre supplémentaire : le texte est une surcouche OSD (`osd-overlay`, format ASS)
//! du lecteur de chaque écran. Il fait donc partie du fond d'écran, sous les icônes, et ne
//! coûte qu'un rendu de texte par changement (au plus une fois par seconde).

pub mod fonts;

use serde::{Deserialize, Serialize};

use crate::monitors::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ClockLang {
    #[default]
    Fr,
    En,
}

/// Ancrage du bloc de texte (pavé numérique : 7 8 9 / 4 5 6 / 1 2 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ClockPosition {
    TopLeft,
    #[default]
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl ClockPosition {
    /// Code d'alignement ASS (`\an`).
    fn an(self) -> u8 {
        match self {
            Self::BottomLeft => 1,
            Self::Bottom => 2,
            Self::BottomRight => 3,
            Self::Left => 4,
            Self::Center => 5,
            Self::Right => 6,
            Self::TopLeft => 7,
            Self::Top => 8,
            Self::TopRight => 9,
        }
    }

    /// Colonne (0 gauche, 1 centre, 2 droite) et ligne (0 haut, 1 milieu, 2 bas).
    fn grid(self) -> (u8, u8) {
        let an = self.an();
        ((an - 1) % 3, 2 - (an - 1) / 3)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ClockScreens {
    /// Sur chaque écran qui affiche un fond.
    #[default]
    All,
    /// Uniquement sur l'écran principal.
    Primary,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClockSettings {
    pub enabled: bool,
    pub show_day: bool,
    pub show_time: bool,
    pub show_date: bool,
    pub seconds: bool,
    pub hour24: bool,
    pub language: ClockLang,
    pub uppercase: bool,
    /// Famille de police (installée sur le système ou importée dans MotionDesk).
    pub font: String,
    pub bold: bool,
    /// Taille de la première ligne, en % de la hauteur de l'écran.
    pub size: f32,
    /// Taille des lignes suivantes, en % de la première.
    pub secondary_size: f32,
    /// Espacement des lettres, en fraction de la taille (0.3 = 30 %).
    pub spacing: f32,
    /// Couleur `#RRGGBB`.
    pub color: String,
    /// Opacité 0–100.
    pub opacity: u8,
    pub shadow: bool,
    pub position: ClockPosition,
    /// Marges horizontale et verticale, en % de l'écran.
    pub offset_x: f32,
    pub offset_y: f32,
    pub screens: ClockScreens,
}

impl Default for ClockSettings {
    fn default() -> Self {
        // Style « MONDAY » : jour en capitales très espacées, heure discrète dessous.
        Self {
            enabled: false,
            show_day: true,
            show_time: true,
            show_date: false,
            seconds: false,
            hour24: true,
            language: ClockLang::Fr,
            uppercase: true,
            font: "Bahnschrift".into(),
            bold: false,
            size: 9.0,
            secondary_size: 30.0,
            spacing: 0.45,
            color: "#FFFFFF".into(),
            opacity: 90,
            shadow: true,
            position: ClockPosition::Top,
            offset_x: 5.0,
            offset_y: 12.0,
            screens: ClockScreens::All,
        }
    }
}

pub const MAX_FONT_NAME: usize = 64;

impl ClockSettings {
    /// Normalise des valeurs reçues de l'interface : bornes, couleur, nom de police sans balise ASS.
    pub fn sanitized(mut self) -> Result<Self, String> {
        self.font = sanitize_font(&self.font);
        if self.font.is_empty() {
            self.font = Self::default().font;
        }
        self.color = parse_color(&self.color).ok_or_else(|| format!("couleur invalide : {}", self.color))?.0;
        let finite = |v: f32, d: f32| if v.is_finite() { v } else { d };
        self.size = finite(self.size, 9.0).clamp(1.0, 40.0);
        self.secondary_size = finite(self.secondary_size, 30.0).clamp(10.0, 150.0);
        self.spacing = finite(self.spacing, 0.0).clamp(0.0, 2.0);
        self.offset_x = finite(self.offset_x, 0.0).clamp(0.0, 45.0);
        self.offset_y = finite(self.offset_y, 0.0).clamp(0.0, 45.0);
        self.opacity = self.opacity.min(100);
        Ok(self)
    }

    pub fn has_content(&self) -> bool {
        self.enabled && (self.show_day || self.show_time || self.show_date)
    }
}

/// Retire tout ce qui pourrait sortir du nom de police dans une balise ASS (`{`, `}`, `\`).
pub fn sanitize_font(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control() && !matches!(c, '{' | '}' | '\\'))
        .take(MAX_FONT_NAME)
        .collect::<String>()
        .trim()
        .to_string()
}

/// `#RRGGBB` → (forme normalisée, couleur ASS `&HBBGGRR&`).
fn parse_color(s: &str) -> Option<(String, String)> {
    let hex = s.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let up = hex.to_ascii_uppercase();
    let (r, g, b) = (&up[0..2], &up[2..4], &up[4..6]);
    Some((format!("#{up}"), format!("&H{b}{g}{r}&")))
}

/// Heure locale décomposée (indépendante de l'API système pour les tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    /// 0 = dimanche … 6 = samedi.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LocalTime {
    #[cfg(windows)]
    pub fn now() -> Self {
        // SAFETY: appel sans précondition.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        Self {
            year: t.wYear,
            month: t.wMonth as u8,
            day: t.wDay as u8,
            weekday: t.wDayOfWeek as u8,
            hour: t.wHour as u8,
            minute: t.wMinute as u8,
            second: t.wSecond as u8,
        }
    }
}

const DAYS_FR: [&str; 7] = ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"];
const DAYS_EN: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS_FR: [&str; 12] =
    ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
const MONTHS_EN: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];

/// Lignes de texte à afficher (dans l'ordre jour, heure, date).
pub fn lines(c: &ClockSettings, t: &LocalTime) -> Vec<String> {
    let wd = (t.weekday % 7) as usize;
    let mi = (t.month.clamp(1, 12) - 1) as usize;
    let mut out = Vec::new();
    if c.show_day {
        out.push(match c.language {
            ClockLang::Fr => DAYS_FR[wd].to_string(),
            ClockLang::En => DAYS_EN[wd].to_string(),
        });
    }
    if c.show_time {
        let (h, suffix) = if c.hour24 {
            (t.hour, "")
        } else {
            let h12 = match t.hour % 12 {
                0 => 12,
                h => h,
            };
            (h12, if t.hour < 12 { " AM" } else { " PM" })
        };
        let hh = if c.hour24 { format!("{h:02}") } else { h.to_string() };
        let s = if c.seconds { format!(":{:02}", t.second) } else { String::new() };
        out.push(format!("{hh}:{:02}{s}{suffix}", t.minute));
    }
    if c.show_date {
        out.push(match c.language {
            ClockLang::Fr => {
                let d = if t.day == 1 { "1er".to_string() } else { t.day.to_string() };
                format!("{d} {} {}", MONTHS_FR[mi], t.year)
            }
            ClockLang::En => format!("{} {}, {}", MONTHS_EN[mi], t.day, t.year),
        });
    }
    if c.uppercase {
        out = out.into_iter().map(|l| l.to_uppercase()).collect();
    }
    out
}

/// Texte d'un événement ASS sans balises (aucune séquence `{`, `}` ni `\` ne doit en sortir).
fn ass_escape(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).map(|c| match c {
        '{' => '(',
        '}' => ')',
        '\\' => '/',
        c => c,
    }).collect()
}

/// Métriques verticales Windows d'une police (`usWinAscent`, `usWinDescent`), en fraction d'em.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontMetrics {
    pub ascent: f32,
    pub descent: f32,
}

impl Default for FontMetrics {
    /// Valeurs typiques d'une police de texte (Arial ≈ 0,91 / 0,21).
    fn default() -> Self {
        Self { ascent: 0.9, descent: 0.22 }
    }
}

impl FontMetrics {
    fn sane(self) -> Self {
        let ok = |v: f32| v.is_finite() && (0.0..=8.0).contains(&v);
        if ok(self.ascent) && ok(self.descent) && self.ascent + self.descent >= 0.5 {
            self
        } else {
            Self::default()
        }
    }
}

/// Interligne de l'horloge (identique à l'aperçu de l'interface).
const LINE_HEIGHT: f32 = 1.15;

/// Événements ASS (pour `osd-overlay … ass-events`, un par ligne de texte, séparés par `\n`) qui
/// placent l'horloge dans `region`, en pixels dans le repère de la fenêtre de rendu.
///
/// libass dimensionne `\fs` sur la hauteur de ligne de la police (ascendante + descendante
/// Windows) et non sur l'em comme le CSS : sans correction, une police à grande hauteur de ligne
/// (Cambria Math) donnerait des lettres minuscules et des lignes très espacées. Chaque ligne est
/// donc placée elle-même, ligne de base calculée comme en CSS, et `\fs` est compensé.
pub fn ass_event(c: &ClockSettings, t: &LocalTime, region: Rect, metrics: FontMetrics) -> Option<String> {
    if !c.has_content() || region.width <= 0 || region.height <= 0 {
        return None;
    }
    let lines = lines(c, t);
    let (_, color) = parse_color(&c.color).unwrap_or_else(|| ("#FFFFFF".into(), "&HFFFFFF&".into()));
    let alpha = 255 - (c.opacity.min(100) as u32 * 255 / 100);
    let rh = region.height as f32;
    let rw = region.width as f32;
    let main = (c.size / 100.0 * rh).max(4.0);
    let second = (main * c.secondary_size / 100.0).max(4.0);

    let (col, row) = c.position.grid();
    let mx = c.offset_x / 100.0 * rw;
    let my = c.offset_y / 100.0 * rh;
    let x = match col {
        0 => region.x as f32 + mx,
        1 => region.x as f32 + rw / 2.0,
        _ => region.x as f32 + rw - mx,
    };
    let y = match row {
        0 => region.y as f32 + my,
        1 => region.y as f32 + rh / 2.0,
        _ => region.y as f32 + rh - my,
    };

    let m = metrics.sane();
    let ratio = m.ascent + m.descent;
    let sizes: Vec<f32> = (0..lines.len()).map(|i| if i == 0 { main } else { second }).collect();
    let block: f32 = sizes.iter().map(|fs| fs * LINE_HEIGHT).sum();
    let mut top = match row {
        0 => y,
        1 => y - block / 2.0,
        _ => y - block,
    };
    // Ancrage haut de la colonne choisie (7 gauche, 8 centre, 9 droite) : chaque ligne est posée
    // par le haut de sa boîte libass, déduit de sa ligne de base.
    let an = 7 + col;
    let font = sanitize_font(&c.font);
    let bold = if c.bold { 1 } else { 0 };
    let depth = (main / 40.0).clamp(1.0, 6.0);
    let shadow_alpha = 255 - (c.opacity.min(100) as u32 * 255 / 100) * 55 / 100;

    let mut shadows = Vec::new();
    let mut texts = Vec::new();
    for (l, fs) in lines.iter().zip(&sizes) {
        let line_h = fs * LINE_HEIGHT;
        // Ligne de base comme en CSS : boîte de contenu centrée dans la hauteur de ligne.
        let baseline = top + line_h / 2.0 + (m.ascent - m.descent) / 2.0 * fs;
        let box_top = baseline - m.ascent * fs;
        let body = format!("{{\\fs{:.0}\\fsp{:.1}}}{}", fs * ratio, fs * c.spacing, ass_escape(l));
        let common = format!("\\q2\\fn{font}\\b{bold}\\bord0\\shad0");
        if c.shadow {
            // Ombre = copie noire décalée et floutée, dessinée AVANT le texte (événement distinct) :
            // avec `\bord0`, `\blur` floute le remplissage lui-même, le texte reste donc sans flou.
            shadows.push(format!(
                "{{\\an{an}\\pos({:.0},{:.0}){common}\\c&H000000&\\1a&H{shadow_alpha:02X}&\\blur{:.1}}}{body}",
                x + depth,
                box_top + depth,
                depth * 1.5,
            ));
        }
        texts.push(format!(
            "{{\\an{an}\\pos({x:.0},{box_top:.0}){common}\\c{color}\\1a&H{alpha:02X}&\\blur0}}{body}"
        ));
        top += line_h;
    }
    shadows.extend(texts);
    Some(shadows.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONDAY: LocalTime = LocalTime { year: 2026, month: 12, day: 7, weekday: 1, hour: 9, minute: 5, second: 3 };

    fn on() -> ClockSettings {
        ClockSettings { enabled: true, ..Default::default() }
    }

    #[test]
    fn default_style_is_monday_in_caps() {
        let c = ClockSettings { language: ClockLang::En, ..on() };
        assert_eq!(lines(&c, &MONDAY), vec!["MONDAY", "09:05"]);
        let c = on();
        assert_eq!(lines(&c, &MONDAY), vec!["LUNDI", "09:05"]);
    }

    #[test]
    fn time_and_date_formats() {
        let c = ClockSettings { uppercase: false, show_date: true, seconds: true, ..on() };
        assert_eq!(lines(&c, &MONDAY), vec!["lundi", "09:05:03", "7 décembre 2026"]);
        let first = LocalTime { day: 1, ..MONDAY };
        assert_eq!(lines(&c, &first)[2], "1er décembre 2026");
        let c = ClockSettings { language: ClockLang::En, hour24: false, show_day: false, show_date: true, uppercase: false, ..on() };
        let pm = LocalTime { hour: 0, ..MONDAY };
        assert_eq!(lines(&c, &pm), vec!["12:05 AM", "December 7, 2026"]);
        let pm = LocalTime { hour: 15, ..MONDAY };
        assert_eq!(lines(&c, &pm)[0], "3:05 PM");
    }

    /// Métriques simples (ascendante 0,8 + descendante 0,2 = 1 em) pour des calculs lisibles.
    const UNIT: FontMetrics = FontMetrics { ascent: 0.8, descent: 0.2 };

    #[test]
    fn ass_event_places_text_and_never_leaks_tags() {
        let c = ClockSettings { font: r"Evil}{\pos(0,0)".into(), position: ClockPosition::BottomRight, ..on() }.sanitized().unwrap();
        assert_eq!(c.font, "Evilpos(0,0)");
        let r = Rect { x: 0, y: 0, width: 1920, height: 1080 };
        let ev = ass_event(&c, &MONDAY, r, UNIT).unwrap();
        let events: Vec<&str> = ev.split('\n').collect();
        // Ombres d'abord (dessinées dessous), puis le texte : une ligne de texte = un événement.
        assert_eq!(events.len(), 4, "{ev}");
        assert!(events[0].starts_with(r"{\an9\pos(1826,815)"), "{}", events[0]);
        assert!(events[0].contains(r"\blur3.6}"), "seule l'ombre est floutée");
        assert!(events[2].starts_with(r"{\an9\pos(1824,812)"), "{}", events[2]);
        assert!(events[2].contains(r"\blur0}"), "texte net");
        assert!(events[2].contains(r"\fnEvilpos(0,0)\"));
        assert!(events[2].ends_with(r"{\fs97\fsp43.7}LUNDI"), "{}", events[2]);
        assert!(events[3].starts_with(r"{\an9\pos(1824,919)"), "{}", events[3]);
        assert!(events[3].ends_with(r"{\fs29\fsp13.1}09:05"), "{}", events[3]);
    }

    #[test]
    fn tall_fonts_are_compensated() {
        // Cambria Math : hauteur de ligne ≈ 5,9 em → `\fs` multiplié d'autant, espacement inchangé.
        let tall = FontMetrics { ascent: 3.0, descent: 2.9 };
        let c = ClockSettings { shadow: false, ..on() };
        let ev = ass_event(&c, &MONDAY, Rect { x: 0, y: 0, width: 1920, height: 1080 }, tall).unwrap();
        assert!(ev.lines().next().unwrap().ends_with(r"{\fs573\fsp43.7}LUNDI"), "{ev}");
        // Métriques absurdes → valeurs par défaut.
        let bad = FontMetrics { ascent: f32::NAN, descent: 0.0 };
        assert_eq!(bad.sane(), FontMetrics::default());
    }

    #[test]
    fn region_offsets_are_respected() {
        let c = ClockSettings { position: ClockPosition::Center, shadow: false, ..on() };
        let ev = ass_event(&c, &MONDAY, Rect { x: 1920, y: 0, width: 1920, height: 1080 }, UNIT).unwrap();
        assert!(ev.starts_with(r"{\an8\pos(2880,475)"), "{ev}");
    }

    #[test]
    fn disabled_or_empty_clock_renders_nothing() {
        let r = Rect { x: 0, y: 0, width: 100, height: 100 };
        assert!(ass_event(&ClockSettings::default(), &MONDAY, r, UNIT).is_none());
        let c = ClockSettings { show_day: false, show_time: false, show_date: false, ..on() };
        assert!(ass_event(&c, &MONDAY, r, UNIT).is_none());
    }

    #[test]
    fn sanitize_clamps_and_validates() {
        let c = ClockSettings { size: 500.0, spacing: f32::NAN, opacity: 250, color: "#abcdef".into(), ..on() }.sanitized().unwrap();
        assert_eq!((c.size, c.spacing, c.opacity, c.color.as_str()), (40.0, 0.0, 100, "#ABCDEF"));
        assert!(ClockSettings { color: "red".into(), ..on() }.sanitized().is_err());
        assert_eq!(parse_color("#102030").unwrap().1, "&H302010&");
    }
}
