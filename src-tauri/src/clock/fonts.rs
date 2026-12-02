//! Polices de l'horloge : familles installées sur le système et polices importées dans
//! `<données>/fonts` (dossier transmis à mpv via `osd-fonts-dir`).
//!
//! Un fichier importé n'est jamais exécuté ni interprété au-delà de sa table `name`, lue avec
//! contrôle des bornes ; il est copié tel quel puis chargé par libass (FreeType).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// Taille maximale d'un fichier de police importé.
pub const MAX_FONT_BYTES: u64 = 30 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportedFont {
    pub family: String,
    /// Nom du fichier dans le dossier des polices.
    pub file: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontList {
    pub system: Vec<String>,
    pub imported: Vec<ImportedFont>,
}

pub fn fonts_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("fonts")
}

fn is_font_ext(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf"))
}

fn be16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Lit le nom de famille d'une police TrueType/OpenType (table `name`, identifiant 1,
/// plateforme Windows Unicode ; anglais américain de préférence).
pub fn family_name(data: &[u8]) -> Option<String> {
    let tag = be32(data, 0)?;
    // 0x00010000 (TrueType), 'OTTO' (CFF), 'true' (TrueType Mac).
    if !matches!(tag, 0x0001_0000 | 0x4F54_544F | 0x7472_7565) {
        return None;
    }
    let num_tables = be16(data, 4)? as usize;
    let name_off = (0..num_tables.min(256)).find_map(|i| {
        let rec = 12 + i * 16;
        (data.get(rec..rec + 4)? == b"name").then(|| be32(data, rec + 8)).flatten()
    })? as usize;
    let count = be16(data, name_off + 2)? as usize;
    let strings = name_off + be16(data, name_off + 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count.min(1024) {
        let r = name_off + 6 + i * 12;
        let (platform, encoding, lang, name_id) = (be16(data, r)?, be16(data, r + 2)?, be16(data, r + 4)?, be16(data, r + 6)?);
        let (len, off) = (be16(data, r + 8)? as usize, be16(data, r + 10)? as usize);
        if name_id != 1 || platform != 3 || !matches!(encoding, 0 | 1) {
            continue;
        }
        let Some(raw) = data.get(strings + off..strings + off + len) else { continue };
        let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        let s = String::from_utf16_lossy(&units);
        let s = super::sanitize_font(&s);
        if s.is_empty() {
            continue;
        }
        let rank = if lang == 0x0409 { 0 } else { 1 };
        if best.as_ref().is_none_or(|(r, _)| rank < *r) {
            best = Some((rank, s));
        }
    }
    best.map(|(_, s)| s)
}

/// Polices importées présentes dans le dossier.
pub fn list_imported(dir: &Path) -> Vec<ImportedFont> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<ImportedFont> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && is_font_ext(p))
        .filter_map(|p| {
            let data = std::fs::read(&p).ok()?;
            Some(ImportedFont {
                family: family_name(&data)?,
                file: p.file_name()?.to_string_lossy().into_owned(),
                path: p.display().to_string(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.family.to_lowercase().cmp(&b.family.to_lowercase()));
    out
}

/// Copie une police dans le dossier MotionDesk après vérification (extension, taille, format).
pub fn import(dir: &Path, src: &Path) -> Result<ImportedFont, String> {
    if !is_font_ext(src) {
        return Err("seuls les fichiers .ttf et .otf sont acceptés".into());
    }
    let meta = std::fs::metadata(src).map_err(|e| format!("fichier illisible : {e}"))?;
    if !meta.is_file() || meta.len() > MAX_FONT_BYTES {
        return Err("fichier de police invalide ou trop volumineux (30 Mo maximum)".into());
    }
    let data = std::fs::read(src).map_err(|e| format!("fichier illisible : {e}"))?;
    let family = family_name(&data).ok_or("ce fichier n'est pas une police TrueType/OpenType lisible")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("dossier des polices : {e}"))?;
    // Nom de fichier sûr : caractères simples uniquement.
    let stem: String = src
        .file_stem()
        .map(|s| s.to_string_lossy().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ')).take(60).collect())
        .unwrap_or_default();
    let stem = if stem.trim().is_empty() { "police".to_string() } else { stem.trim().to_string() };
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("ttf").to_ascii_lowercase();
    let mut dest = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while dest.exists() {
        if std::fs::read(&dest).is_ok_and(|d| d == data) {
            break; // déjà importée
        }
        dest = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    std::fs::write(&dest, &data).map_err(|e| format!("copie de la police : {e}"))?;
    Ok(ImportedFont {
        family,
        file: dest.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(),
        path: dest.display().to_string(),
    })
}

/// Supprime une police importée (nom de fichier simple, sans chemin).
pub fn remove(dir: &Path, file: &str) -> Result<(), String> {
    let p = Path::new(file);
    if p.components().count() != 1 || !is_font_ext(p) {
        return Err("nom de fichier invalide".into());
    }
    std::fs::remove_file(dir.join(p)).map_err(|e| format!("suppression impossible : {e}"))
}

/// Familles de polices installées (noms GDI, sans les variantes verticales « @ »).
#[cfg(windows)]
pub fn system_families() -> Vec<String> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Graphics::Gdi::{
        EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, LOGFONTW, TEXTMETRICW,
    };

    unsafe extern "system" fn cb(lf: *const LOGFONTW, _tm: *const TEXTMETRICW, _ty: u32, lparam: LPARAM) -> i32 {
        let set = &mut *(lparam.0 as *mut BTreeSet<String>);
        let name = &(*lf).lfFaceName;
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        let s = String::from_utf16_lossy(&name[..end]);
        if !s.is_empty() && !s.starts_with('@') {
            set.insert(s);
        }
        1
    }

    let mut set = BTreeSet::new();
    let lf = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..Default::default() };
    // SAFETY: DC de l'écran libéré à la fin ; le rappel ne fait qu'insérer dans `set`.
    unsafe {
        let dc = GetDC(None);
        EnumFontFamiliesExW(dc, &lf, Some(cb), LPARAM(&mut set as *mut _ as isize), 0);
        ReleaseDC(None, dc);
    }
    let mut v: Vec<String> = set.into_iter().collect();
    v.sort_by_key(|s| s.to_lowercase());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Police minimale : en-tête + une table `name` avec une entrée Windows (famille).
    fn fake_font(family: &str) -> Vec<u8> {
        let name_utf16: Vec<u8> = family.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        let mut f = Vec::new();
        f.extend(0x0001_0000u32.to_be_bytes());
        f.extend(1u16.to_be_bytes()); // numTables
        f.extend([0u8; 6]);
        let name_off = 12 + 16;
        f.extend(b"name");
        f.extend(0u32.to_be_bytes());
        f.extend((name_off as u32).to_be_bytes());
        f.extend(0u32.to_be_bytes());
        // table name : format, count=1, stringOffset = 6 + 12
        f.extend(0u16.to_be_bytes());
        f.extend(1u16.to_be_bytes());
        f.extend(18u16.to_be_bytes());
        for v in [3u16, 1, 0x0409, 1, name_utf16.len() as u16, 0] {
            f.extend(v.to_be_bytes());
        }
        f.extend(name_utf16);
        f
    }

    #[test]
    fn reads_family_name() {
        assert_eq!(family_name(&fake_font("Anurati")).as_deref(), Some("Anurati"));
        assert_eq!(family_name(&fake_font("Bad{\\x}")).as_deref(), Some("Badx"));
        assert_eq!(family_name(b"not a font"), None);
        let mut truncated = fake_font("Anurati");
        truncated.truncate(40);
        assert_eq!(family_name(&truncated), None, "bornes vérifiées");
    }

    #[test]
    fn import_list_and_remove() {
        let base = std::env::temp_dir().join(format!("motiondesk-fonts-{}", std::process::id()));
        let dir = base.join("fonts");
        let src = base.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let f = src.join("Anurati-Regular.otf");
        std::fs::write(&f, fake_font("Anurati")).unwrap();
        let imported = import(&dir, &f).unwrap();
        assert_eq!(imported.family, "Anurati");
        // Même fichier : pas de doublon.
        assert_eq!(import(&dir, &f).unwrap().file, imported.file);
        assert_eq!(list_imported(&dir).len(), 1);
        let bad = src.join("x.ttf");
        std::fs::write(&bad, b"nope").unwrap();
        assert!(import(&dir, &bad).is_err());
        assert!(import(&dir, &src.join("x.exe")).is_err());
        assert!(remove(&dir, "../x.ttf").is_err());
        remove(&dir, &imported.file).unwrap();
        assert!(list_imported(&dir).is_empty());
        let _ = std::fs::remove_dir_all(base);
    }
}

/// Rend une police importée utilisable par GDI dans ce processus seulement (mesures).
#[cfg(windows)]
pub fn register_private(path: &Path) {
    use windows::core::HSTRING;
    use windows::Win32::Graphics::Gdi::{AddFontResourceExW, FONT_RESOURCE_CHARACTERISTICS};
    const FR_PRIVATE: u32 = 0x10;
    // SAFETY: chaîne valide pendant l'appel ; police privée au processus, libérée à sa fin.
    unsafe {
        AddFontResourceExW(&HSTRING::from(path.as_os_str()), FONT_RESOURCE_CHARACTERISTICS(FR_PRIVATE), None);
    }
}

/// Enregistre toutes les polices importées du dossier (voir [`register_private`]).
#[cfg(windows)]
pub fn register_imported(dir: &Path) {
    for f in list_imported(dir) {
        register_private(Path::new(&f.path));
    }
}

/// Ascendante et descendante Windows de la police, en fraction d'em.
///
/// libass dimensionne le texte sur la hauteur de ligne de la police (`usWinAscent +
/// usWinDescent`, comme VSFilter), alors que l'interface (CSS) le dimensionne sur l'em. Pour
/// les polices à très grande hauteur de ligne (Cambria Math ≈ 5,9), le texte serait minuscule :
/// multiplier `\fs` par ce rapport donne des lettres de la même taille que dans l'aperçu.
#[cfg(windows)]
pub fn font_metrics(family: &str) -> super::FontMetrics {
    use windows::Win32::Graphics::Gdi::{
        CreateFontIndirectW, DeleteObject, GetDC, GetTextMetricsW, ReleaseDC, SelectObject, LOGFONTW, TEXTMETRICW,
    };
    const EM: i32 = 1000;
    let mut lf = LOGFONTW { lfHeight: -EM, ..Default::default() };
    for (dst, src) in lf.lfFaceName.iter_mut().take(31).zip(family.encode_utf16()) {
        *dst = src;
    }
    let mut tm = TEXTMETRICW::default();
    // SAFETY: police et DC créés puis libérés localement.
    let ok = unsafe {
        let font = CreateFontIndirectW(&lf);
        if font.is_invalid() {
            return super::FontMetrics::default();
        }
        let dc = GetDC(None);
        let old = SelectObject(dc, font.into());
        let ok = GetTextMetricsW(dc, &mut tm).as_bool();
        SelectObject(dc, old);
        ReleaseDC(None, dc);
        let _ = DeleteObject(font.into());
        ok
    };
    if !ok {
        return super::FontMetrics::default();
    }
    super::FontMetrics { ascent: tm.tmAscent as f32 / EM as f32, descent: tm.tmDescent as f32 / EM as f32 }
}

#[cfg(test)]
mod metric_tests {
    #[test]
    fn font_metrics_detect_tall_fonts() {
        let r = |f: &str| { let m = super::font_metrics(f); m.ascent + m.descent };
        let normal = r("Arial");
        assert!((1.0..1.3).contains(&normal), "Arial : {normal}");
        let math = r("Cambria Math");
        // Police présente sur toutes les installations Windows récentes.
        assert!(math > 3.0, "Cambria Math : {math}");
    }
}
