//! The avatars she can be: every .vrm file in ~/.local/share/deskmate (on Windows in
//! %APPDATA%\deskmate), and beside the program itself or in a folder `avatars` there.

use std::path::{Path, PathBuf};

pub fn dir() -> Option<PathBuf> {
    #[cfg(windows)]
    return crate::stats::app_data();
    #[cfg(not(windows))]
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/deskmate"))
}

/// Everywhere avatars are looked for.
fn dirs() -> Vec<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf()));
    dir().into_iter().chain(beside.iter().map(|d| d.join("avatars"))).chain(beside.clone()).collect()
}

/// The avatars there are, by name (one of each: her own folder goes first).
pub fn list() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    for d in dirs() {
        let Ok(files) = std::fs::read_dir(d) else { continue };
        for p in files.flatten().map(|e| e.path()) {
            let is = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("vrm")) && p.is_file();
            if is && !v.iter().any(|q| name(q).eq_ignore_ascii_case(&name(&p))) {
                v.push(p);
            }
        }
    }
    v.sort_by_key(|p| name(p).to_lowercase());
    v
}

/// What an avatar is called: its file name.
pub fn name(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Medea".into())
}

/// An avatar's portrait (width, height, four bytes a pixel), without loading all the rest of it.
pub fn portrait(p: &Path) -> Option<(u32, u32, Vec<u8>)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p).ok()?;
    let whole = f.metadata().ok()?.len();
    let mut head = [0u8; 20];
    f.read_exact(&mut head).ok()?;
    let n = u32::from_le_bytes(head[12..16].try_into().ok()?) as u64;
    if &head[..4] != b"glTF" || n > whole {
        return None;
    }
    let mut text = vec![0u8; n as usize];
    f.read_exact(&mut text).ok()?;
    let j: serde_json::Value = serde_json::from_slice(&text).ok()?;
    let texture = j["extensions"]["VRM"]["meta"]["texture"].as_u64()? as usize;
    let image = j["textures"][texture]["source"].as_u64()? as usize;
    let view = &j["bufferViews"][j["images"][image]["bufferView"].as_u64()? as usize];
    let (from, len) = (view["byteOffset"].as_u64().unwrap_or(0), view["byteLength"].as_u64()?);
    if len > whole {
        return None;
    }
    // (after the text come eight bytes about the rest, then the rest)
    f.seek(SeekFrom::Start(20 + n + 8 + from)).ok()?;
    let mut b = vec![0u8; len as usize];
    f.read_exact(&mut b).ok()?;
    let img = image::load_from_memory(&b).ok()?.to_rgba8();
    Some((img.width(), img.height(), img.into_raw()))
}

/// An installed avatar's name, or a path to any .vrm file.
pub fn find(which: &str) -> Option<PathBuf> {
    let file = Path::new(which);
    if file.is_file() {
        return file.canonicalize().ok();
    }
    let now = called_now(which);
    list().into_iter().find(|p| name(p).eq_ignore_ascii_case(which)).or_else(|| list().into_iter().find(|p| name(p).eq_ignore_ascii_case(now)))
}

/// Avatars that have been given another name since.
fn called_now(name: &str) -> &str {
    if name.eq_ignore_ascii_case("Knight") { "Sora" } else { name }
}

/// The avatar that was saved as the last one chosen: if its file is gone, the same one under her new name.
pub fn saved(path: &str) -> Option<PathBuf> {
    let p = PathBuf::from(path);
    if p.exists() {
        return Some(p);
    }
    let now = p.with_file_name(format!("{}.vrm", called_now(&name(&p))));
    // (or the whole folder has moved)
    if now.exists() { Some(now) } else { find(&name(&now)) }
}

/// Medea herself, or failing her whoever there is.
pub fn medea() -> PathBuf {
    let here = PathBuf::from("Medea.vrm");
    find("Medea").or_else(|| here.exists().then_some(here.clone())).or_else(|| list().into_iter().next()).unwrap_or(here)
}

#[cfg(test)]
mod tests {
    /// The quick way to an avatar's portrait finds the same picture as loading the avatar does.
    #[test]
    fn portrait_is_the_one_in_the_avatar() {
        let Some(p) = std::env::var_os("MEDEA_TEST_MODEL").map(std::path::PathBuf::from) else { return };
        let m = crate::model::load(&p.to_string_lossy()).unwrap();
        let t = m.thumbnail.and_then(|t| m.textures.get(t)).expect("a portrait");
        let q = super::portrait(&p).expect("found quickly, too");
        assert_eq!((t.width, t.height), (q.0, q.1));
        assert!(t.rgba == q.2, "another picture");
        assert!(super::portrait(std::path::Path::new("Cargo.toml")).is_none());
    }
}
