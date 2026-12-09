//! Configuration of the engine: layered ini files and localised text.
//!
//! The engine has two configuration files, selected per class by its config name: `System` (the main ini, `DeusEx.ini`)
//! and `User` (`User.ini`); other names refer to ini files of that name (`OpenGlDrv`). Each is a stack of layers, lowest
//! first: the shipped defaults (`Default.ini` / `DefUser.ini`), the ini in the game folder (read only, so the settings of an
//! existing installation carry over), and the port's own file in the per-user configuration directory. Only the last layer
//! is ever written. Localised text comes from `<Package>.int` in the game's `System` folder.
#![forbid(unsafe_code)]

mod ini;

pub use ini::{decode, unquote, Ini, Section};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The per-user configuration directory of this port (`$XDG_CONFIG_HOME/deus-ex-aerugo`, else `~/.config/deus-ex-aerugo`; on
/// Windows `%APPDATA%\deus-ex-aerugo`); never the game's folder.
pub fn user_config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from)?;
    // an empty or relative XDG_CONFIG_HOME counts as unset (XDG Base Directory specification)
    #[cfg(not(windows))]
    let base = {
        let absolute = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
        std::env::var_os("XDG_CONFIG_HOME").and_then(absolute).or_else(|| std::env::var_os("HOME").and_then(absolute).map(|h| h.join(".config")))?
    };
    let dir = base.join("deus-ex-aerugo");
    static MOVED: std::sync::Once = std::sync::Once::new();
    MOVED.call_once(|| move_development_config(&base, &dir));
    Some(dir)
}

/// Settings made under the project's development name (`deusex_shin/`, its settings in `DXShin.ini`) move to the
/// current names once, when there is nothing under the new name yet.
fn move_development_config(base: &Path, dir: &Path) {
    let old = base.join("deusex_shin");
    if dir.exists() || !old.is_dir() || std::fs::rename(&old, dir).is_err() {
        return;
    }
    let (from, to) = (dir.join("DXShin.ini"), dir.join("Aerugo.ini"));
    if let Ok(text) = std::fs::read_to_string(&from) {
        if std::fs::write(&to, text.replace("[DXShin.ShinSettings]", "[Aerugo.AerugoSettings]")).is_ok() {
            let _ = std::fs::remove_file(&from);
        }
    }
}

#[derive(Debug, Default)]
struct Stack {
    /// Lowest layer first.
    layers: Vec<Ini>,
    /// The writable per-user layer (also the last element of `layers`).
    user: Ini,
    dirty: bool,
    /// The user file exists but could not be read (no permission, an I/O error): it is never written, so the player's
    /// settings in it are not replaced by this session's few changes.
    keep: bool,
    /// The user layer's file name, as the logical name was first spelled (`DXProbe` -> `DXProbe.ini`).
    user_name: String,
}

/// A package's localised text with its sections indexed by lower-case name (a translated conversation package has
/// thousands, looked up for every object loaded).
#[derive(Debug)]
struct LocText {
    ini: Ini,
    index: HashMap<String, usize>,
}

impl LocText {
    fn section(&self, name: &str) -> Option<&ini::Section> {
        self.index.get(&name.to_ascii_lowercase()).map(|&i| &self.ini.sections[i])
    }
}

#[derive(Debug, Default)]
pub struct Config {
    system_dir: PathBuf,
    user_dir: Option<PathBuf>,
    stacks: HashMap<String, Stack>,
    loc: HashMap<String, Option<LocText>>,
    /// `[Engine.Engine] Language` (lower case; "int" when unset), read once.
    language: Option<String>,
}

/// File names (without extension) of the layers of a logical file, lowest first, and the name of the user layer.
fn layer_names(logical: &str) -> (Vec<String>, String) {
    match logical.to_ascii_lowercase().as_str() {
        "system" | "deusex" => (vec!["Default".into(), "DeusEx".into()], "DeusEx".into()),
        "user" => (vec!["DefUser".into(), "User".into()], "User".into()),
        _ => (vec![logical.to_string()], logical.to_string()),
    }
}

fn canonical(logical: &str) -> String {
    match logical.to_ascii_lowercase().as_str() {
        "system" | "deusex" => "system".into(),
        other => other.to_string(),
    }
}

fn read_ini(path: &Path) -> Ini {
    std::fs::read(path).map(|b| Ini::parse(&decode(&b))).unwrap_or_default()
}

/// A user file: empty when there is none yet, `Err` when it exists but cannot be read.
fn read_user_ini(path: &Path) -> std::io::Result<Ini> {
    match std::fs::read(path) {
        Ok(b) => Ok(Ini::parse(&decode(&b))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Ini::default()),
        Err(e) => Err(e),
    }
}

/// Writes `bytes` to `path` so that a crash or a full disk never leaves a cut file: a temporary file beside it, flushed
/// to the disk, then renamed over the old one (the old file stays whole until the rename).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

impl Config {
    /// `system_dir` is the game's `System` folder (never written); `user_dir` the per-user directory for the port's own files.
    pub fn new(system_dir: &Path, user_dir: Option<&Path>) -> Config {
        Config { system_dir: system_dir.to_path_buf(), user_dir: user_dir.map(Path::to_path_buf), stacks: HashMap::new(), loc: HashMap::new(), language: None }
    }

    /// Reads the stack of a logical file now (idempotent). Call before reading; lookups of files never loaded find nothing.
    pub fn load(&mut self, logical: &str) {
        let key = canonical(logical);
        if self.stacks.contains_key(&key) {
            return;
        }
        let (names, user_name) = layer_names(logical);
        let mut layers: Vec<Ini> = names.iter().map(|n| read_ini(&self.system_dir.join(format!("{n}.ini")))).collect();
        // the mods' ini files of the same names go over the game's (the player's own layer still wins)
        let mods = ue_package::mods::current();
        for n in &names {
            for src in mods.inis.get(&n.to_ascii_lowercase()).into_iter().flatten() {
                if let Ok(b) = src.read() {
                    layers.push(Ini::parse(&decode(&b)));
                }
            }
        }
        let (user, keep) = match self.user_dir.as_ref().map(|d| d.join(format!("{user_name}.ini"))) {
            Some(path) => match read_user_ini(&path) {
                Ok(ini) => (ini, false),
                Err(e) => {
                    eprintln!("config: cannot read {}: {e}; it is left as it is and this session's changes to it are not saved", path.display());
                    (Ini::default(), true)
                }
            },
            None => (Ini::default(), false),
        };
        layers.push(user.clone());
        self.stacks.insert(key, Stack { layers, user, dirty: false, keep, user_name });
    }

    /// The value of `section`/`key` in the logical file, from the highest layer that has it. Quotes are kept.
    pub fn value(&self, logical: &str, section: &str, key: &str) -> Option<String> {
        let st = self.stacks.get(&canonical(logical))?;
        st.layers.iter().rev().find_map(|l| l.get(section, key)).map(str::to_string)
    }

    /// The value of `section`/`key` in the port's own (user) layer only: settings this port saved, not the shipped or
    /// game-folder defaults.
    pub fn user_value(&mut self, logical: &str, section: &str, key: &str) -> Option<String> {
        self.load(logical);
        self.stacks.get(&canonical(logical))?.user.get(section, key).map(str::to_string)
    }

    /// Every key of `section` in the logical file with its value from the highest layer that has it, in the order the
    /// keys first appear (what `GConfig->GetSection` hands out). Loads the file if needed.
    pub fn section_entries(&mut self, logical: &str, section: &str) -> Vec<(String, String)> {
        self.load(logical);
        let mut out: Vec<(String, String)> = Vec::new();
        let Some(st) = self.stacks.get(&canonical(logical)) else { return out };
        for l in &st.layers {
            let Some(sec) = l.section(section) else { continue };
            for (k, v) in &sec.entries {
                match out.iter_mut().find(|(ok, _)| ok.eq_ignore_ascii_case(k)) {
                    Some(e) => e.1 = v.clone(),
                    None => out.push((k.clone(), v.clone())),
                }
            }
        }
        out
    }

    /// Every value of a key that may repeat (`Paths=`), from the highest layer that has the key, in file order.
    pub fn values(&mut self, logical: &str, section: &str, key: &str) -> Vec<String> {
        self.load(logical);
        let Some(st) = self.stacks.get(&canonical(logical)) else { return Vec::new() };
        for l in st.layers.iter().rev() {
            let Some(sec) = l.section(section) else { continue };
            let v: Vec<String> = sec.entries.iter().filter(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone()).collect();
            if !v.is_empty() {
                return v;
            }
        }
        Vec::new()
    }

    /// Does any layer have this section?
    pub fn has_section(&self, logical: &str, section: &str) -> bool {
        self.stacks.get(&canonical(logical)).map(|st| st.layers.iter().any(|l| l.section(section).is_some())).unwrap_or(false)
    }

    /// Sets a value in the user layer (loads the file if needed). Nothing is written until `save`.
    pub fn set(&mut self, logical: &str, section: &str, key: &str, value: &str) {
        self.load(logical);
        let st = self.stacks.get_mut(&canonical(logical)).unwrap();
        st.user.set(section, key, value);
        let last = st.layers.len() - 1;
        st.layers[last].set(section, key, value);
        st.dirty = true;
    }

    /// Writes the changed user layers to the user directory (`write_atomic`). Without one, nothing happens. A user file
    /// that could not be read is never written. A failure is also logged (callers in the game do not stop for it).
    pub fn save(&mut self) -> std::io::Result<()> {
        let Some(dir) = self.user_dir.clone() else { return Ok(()) };
        for st in self.stacks.values_mut().filter(|s| s.dirty && !s.keep) {
            let path = dir.join(format!("{}.ini", st.user_name));
            let r = std::fs::create_dir_all(&dir).and_then(|_| write_atomic(&path, st.user.to_text().as_bytes()));
            if let Err(e) = r {
                eprintln!("config: cannot write {}: {e}", path.display());
                return Err(e);
            }
            st.dirty = false;
        }
        Ok(())
    }

    /// The language of the localised text: `[Engine.Engine] Language` of the system configuration (the game's
    /// `DeusEx.ini`, a mod's, the player's), lower case; "int" (the game's English) when unset or not a plain word.
    pub fn language(&mut self) -> String {
        if let Some(l) = &self.language {
            return l.clone();
        }
        self.load("System");
        let l = self.value("System", "Engine.Engine", "Language").map(|v| unquote(&v).to_ascii_lowercase()).filter(|v| !v.is_empty() && v.len() <= 16 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).unwrap_or_else(|| "int".into());
        self.language = Some(l.clone());
        l
    }

    /// The localised text of a package, as one ini: layered key by key, later winning: the game's `<package>.int`, every
    /// mod's in order, then the same for `<package>.<language>` when a language is set (so a missing key falls back
    /// to the game's English). `None` when no layer exists.
    fn loc_ini(&mut self, package: &str) -> Option<&LocText> {
        let key = package.to_ascii_lowercase();
        if !self.loc.contains_key(&key) {
            let lang = self.language();
            let exts: Vec<&str> = if lang == "int" { vec!["int"] } else { vec!["int", lang.as_str()] };
            let listing: Vec<PathBuf> = std::fs::read_dir(&self.system_dir).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
            let mut merged: Option<Ini> = None;
            for ext in exts {
                let mut layers = Vec::new();
                let game = listing.iter().find(|p| {
                    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) && p.file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(package))
                });
                if let Some(p) = game {
                    layers.push(read_ini(p));
                }
                for src in ue_package::mods::files(&format!("{package}.{ext}")) {
                    if let Ok(b) = src.read() {
                        layers.push(Ini::parse(&decode(&b)));
                    }
                }
                for l in layers {
                    merged.get_or_insert_with(Ini::default).merge(l);
                }
            }
            let text = merged.map(|ini| {
                let index = ini.sections.iter().enumerate().map(|(i, s)| (s.name.to_ascii_lowercase(), i)).collect();
                LocText { ini, index }
            });
            self.loc.insert(key.clone(), text);
        }
        self.loc.get(&key)?.as_ref()
    }

    /// Localised text: `[section]` `key` of the package's localised text (`loc_ini`).
    pub fn localized(&mut self, package: &str, section: &str, key: &str) -> Option<String> {
        let s = self.loc_ini(package)?.section(section)?;
        s.entries.iter().rev().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone())
    }

    /// Every key of `[section]` of the package's localised text with its value (the last of a repeated key).
    pub fn localized_section(&mut self, package: &str, section: &str) -> Vec<(String, String)> {
        let Some(s) = self.loc_ini(package).and_then(|i| i.section(section)) else { return Vec::new() };
        let mut out: Vec<(String, String)> = Vec::new();
        for (k, v) in &s.entries {
            match out.iter_mut().find(|(o, _)| o.eq_ignore_ascii_case(k)) {
                Some(e) => e.1 = v.clone(),
                None => out.push((k.clone(), v.clone())),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ue-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn layers_override_and_only_the_user_layer_is_written() {
        let sys = temp("sys");
        let usr = temp("usr").join("cfg");
        std::fs::write(sys.join("DefUser.ini"), "[A.B]\nx=1\ny=1\n").unwrap();
        std::fs::write(sys.join("User.ini"), "[A.B]\ny=2\n").unwrap();
        let mut c = Config::new(&sys, Some(&usr));
        c.load("User");
        assert_eq!(c.value("User", "A.B", "x").as_deref(), Some("1"));
        assert_eq!(c.value("user", "a.b", "y").as_deref(), Some("2"));
        c.set("User", "A.B", "y", "3");
        assert_eq!(c.value("User", "A.B", "y").as_deref(), Some("3"));
        c.save().unwrap();
        assert_eq!(std::fs::read_to_string(sys.join("User.ini")).unwrap(), "[A.B]\ny=2\n", "the game folder is never written");
        let mut again = Config::new(&sys, Some(&usr));
        again.load("User");
        assert_eq!(again.value("User", "A.B", "y").as_deref(), Some("3"));
        assert_eq!(again.value("User", "A.B", "x").as_deref(), Some("1"));
    }

    #[test]
    fn int_files_give_localised_text() {
        let sys = temp("int");
        std::fs::write(sys.join("Thing.int"), "[Cls]\nMsg=\"Hello %s\"\n").unwrap();
        let mut c = Config::new(&sys, None);
        assert_eq!(c.localized("thing", "cls", "Msg").map(|v| unquote(&v)).as_deref(), Some("Hello %s"));
        assert_eq!(c.localized("Nope", "Cls", "Msg"), None);
    }

    #[test]
    fn a_language_falls_back_to_the_games_english_key_by_key() {
        let sys = temp("lang");
        std::fs::write(sys.join("DeusEx.ini"), "[Engine.Engine]\nLanguage=PT\n").unwrap();
        std::fs::write(sys.join("Thing.int"), "[Cls]\nA=one\nB=two\n[Other]\nC=three\n").unwrap();
        // UTF-8 with a byte order mark, as a modder's editor writes it
        std::fs::write(sys.join("Thing.pt"), "\u{feff}[Cls]\nB=dois \u{e7}\n").unwrap();
        let mut c = Config::new(&sys, None);
        assert_eq!(c.language(), "pt");
        assert_eq!(c.localized("Thing", "Cls", "A").as_deref(), Some("one"), "not translated: the English");
        assert_eq!(c.localized("Thing", "Cls", "B").as_deref(), Some("dois \u{e7}"));
        assert_eq!(c.localized_section("Thing", "cls"), [("A".to_string(), "one".to_string()), ("B".to_string(), "dois \u{e7}".to_string())]);
        // no Language: the English only
        std::fs::write(sys.join("DeusEx.ini"), "[Engine.Engine]\nGameRenderDevice=x\n").unwrap();
        let mut c = Config::new(&sys, None);
        assert_eq!(c.language(), "int");
        assert_eq!(c.localized("Thing", "Cls", "B").as_deref(), Some("two"));
    }

    /// A user file that exists but cannot be read is left alone: changes are not written over it.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_user_file_is_never_overwritten() {
        use std::os::unix::fs::PermissionsExt;
        let sys = temp("sys-unreadable");
        let usr = temp("usr-unreadable");
        std::fs::write(sys.join("DefUser.ini"), "[A.B]\nx=1\n").unwrap();
        let file = usr.join("User.ini");
        std::fs::write(&file, "[A.B]\nx=5\nmany=settings\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o200)).unwrap();
        // root reads anything: nothing to test there
        if std::fs::read(&file).is_ok() {
            return;
        }
        let mut c = Config::new(&sys, Some(&usr));
        c.load("User");
        c.set("User", "A.B", "x", "7");
        assert_eq!(c.value("User", "A.B", "x").as_deref(), Some("7"), "the session still sees its change");
        c.save().unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[A.B]\nx=5\nmany=settings\n");
        // a missing file is still created
        std::fs::remove_file(&file).unwrap();
        let mut c = Config::new(&sys, Some(&usr));
        c.load("User");
        c.set("User", "A.B", "x", "7");
        c.save().unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("x=7"));
        assert!(!usr.join("User.ini.tmp").exists(), "no temporary file left");
    }
}

#[cfg(test)]
mod development_name {
    #[test]
    fn settings_move_to_the_current_names_once() {
        let base = std::env::temp_dir().join(format!("aerugo-move-test-{}", std::process::id()));
        let (old, new) = (base.join("deusex_shin"), base.join("deus-ex-aerugo"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("DXShin.ini"), "[DXShin.ShinSettings]\nVSync=2\n").unwrap();
        std::fs::write(old.join("Input.ini"), "x").unwrap();
        super::move_development_config(&base, &new);
        assert!(!old.exists());
        assert_eq!(std::fs::read_to_string(new.join("Aerugo.ini")).unwrap(), "[Aerugo.AerugoSettings]\nVSync=2\n");
        assert!(!new.join("DXShin.ini").exists() && new.join("Input.ini").exists());
        // a second folder under the old name is left alone once the new one exists
        std::fs::create_dir_all(&old).unwrap();
        super::move_development_config(&base, &new);
        assert!(old.exists());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
