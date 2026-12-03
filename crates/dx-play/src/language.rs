//! Language packs (`docs/MODDING.md`): `--export-text` writes every text of the player's own game as templates for a
//! translation, named and laid out as a mod reads them back: the localised text files (`System/<Package>.int`), the
//! conversations' lines as object text (`System/DeusExConText.int`, one section per line), the books, datacubes and
//! emails (`Text/<Package>/<Name>.txt`), and which characters the game's fonts can draw (`fonts.txt`).

use crate::Session;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;
use ue_vm::Value;

/// What `export_text` wrote.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TextExport {
    pub int_files: usize,
    pub conversations: usize,
    pub lines: usize,
    pub texts: usize,
    pub fonts: usize,
}

/// A value as a quoted object-text value: `"..."` with `\"`, `\\` and `\n` (what `apply_object_text` reads back).
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // UTF-8 with a byte order mark: what editors and the game's reader both take for UTF-8
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(text.as_bytes());
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes the templates of a language pack for the game in `game` into `out` (see the module).
pub fn export_text(game: &Path, out: &Path) -> Result<TextExport, String> {
    let system = game.join("System");
    let mut n = TextExport::default();
    let mut listing: Vec<_> = std::fs::read_dir(&system).map_err(|e| format!("{}: {e}", system.display()))?.flatten().map(|e| e.path()).collect();
    listing.sort();
    // 1. the localised text files, as they are (UTF-8)
    for p in &listing {
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("int")) {
            continue;
        }
        let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        write(&out.join("System").join(name), &ue_config::decode(&bytes))?;
        n.int_files += 1;
    }
    // 2. the conversations: every line the player reads, as the object text of its object
    let mut s = Session::open(game, "DX").map_err(|e| e.to_string())?;
    let con = conversations(&mut s, &listing, &mut n)?;
    write(&out.join("System").join("DeusExConText.int"), &con)?;
    // Aerugo's own menus (its script package has no .int: the texts are its classes' defaults)
    write(&out.join("System").join("Aerugo.int"), &own_texts(&mut s, "Aerugo"))?;
    n.int_files += 1;
    // 3. books, datacubes, emails, bulletins
    for p in &listing {
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("u")) {
            continue;
        }
        let Ok(pkg) = ue_package::Package::open(p) else { continue };
        let pkg_name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        for e in 0..pkg.exports.len() {
            if pkg.export_class_name(e) != "ExtString" {
                continue;
            }
            let Ok(text) = ue_assets::text::load_ext_string(&pkg, e) else { continue };
            let name = pkg.name(pkg.exports[e].object_name).to_string();
            write(&out.join("Text").join(&pkg_name).join(format!("{name}.txt")), &text)?;
            n.texts += 1;
        }
    }
    // 4. the characters each font of the game can draw
    write(&out.join("fonts.txt"), &fonts(&listing, &mut n))?;
    write(&out.join("README.txt"), README)?;
    Ok(n)
}

const README: &str = "Templates for a Deus Ex Aerugo language pack, made from your own copy of the game.\n\
Translate the files you want, keep their names and folders, and put them in a folder or zip in Mods.\n\
Untranslated keys and files keep the game's English. The full guide: docs/MODDING.md in Aerugo's repository\n\
(https://github.com/Rugaliz/Deus-Ex-Aerugo/blob/main/docs/MODDING.md).\n\
These files contain the game's own text: they are yours to translate, not to share as they are.\n";

/// The localised texts a script package's classes set themselves (their default properties), as its `.int` would hold
/// them: Aerugo's own menu choices and screens, which ship without one.
pub fn own_texts(s: &mut Session, package: &str) -> String {
    const CPF_LOCALIZED: u32 = 0x8000;
    let mut out = format!("; Deus Ex Aerugo language pack template: the texts of {package}.u (Aerugo's own menus, MIT licence).\n");
    let vm = &mut s.vm;
    for i in 0..vm.reg.class_count() {
        let c = ue_registry::ClassId(i as u32);
        let cd = vm.reg.class(c);
        if !vm.reg.packages[cd.package].name.eq_ignore_ascii_case(package) {
            continue;
        }
        let cname = vm.reg.names.str(cd.name).to_string();
        let parent = cd.super_id.map(|p| vm.reg.names.str(vm.reg.class(p).name).to_string());
        let props: Vec<(String, u32)> = vm.reg.chain(c).into_iter().flat_map(|o| vm.reg.class(o).props.clone()).filter(|p| p.flags & CPF_LOCALIZED != 0).map(|p| (vm.reg.names.str(p.name).to_string(), p.dim.max(1))).collect();
        let mut lines = String::new();
        let mut done = HashSet::new();
        for (prop, dim) in props {
            if !done.insert(prop.to_ascii_lowercase()) {
                continue;
            }
            for k in 0..dim {
                let Some(Value::Str(v)) = vm.default_value_of(&cname, &prop, k) else { continue };
                let inherited = parent.as_deref().and_then(|p| vm.default_value_of(p, &prop, k));
                if v.is_empty() || inherited == Some(Value::Str(v.clone())) {
                    continue;
                }
                let key = if dim > 1 { format!("{prop}[{k}]") } else { prop.clone() };
                let _ = writeln!(lines, "{key}={}", quote(&v));
            }
        }
        if !lines.is_empty() {
            let _ = write!(out, "\n[{cname}]\n{lines}");
        }
    }
    out
}

/// The conversation lines of `DeusExConText.u` as object text, each with its conversation, speaker and listener.
fn conversations(s: &mut Session, listing: &[std::path::PathBuf], n: &mut TextExport) -> Result<String, String> {
    let path = listing.iter().find(|p| p.file_name().is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case("DeusExConText.u"))).ok_or("no DeusExConText.u in System")?;
    let pkg = ue_package::Package::open(path).map_err(|e| e.to_string())?;
    let mut out = String::new();
    out.push_str("; Deus Ex Aerugo language pack template: the conversations (DeusExConText), from your own copy of the game.\n");
    out.push_str("; Each section is one object of the package; translate the values, keep the section names and keys.\n");
    out.push_str("; Values are quoted; inside them \\\" is a quote, \\\\ a backslash and \\n a line break.\n");
    let vm = &mut s.vm;
    let str_of = |vm: &ue_vm::Vm, o: u32, p: &str| match vm.get_prop(o, p, 0) {
        Ok(Value::Str(t)) => t,
        Ok(Value::Name(id)) => vm.reg.names.str(id).to_string(),
        _ => String::new(),
    };
    let obj_of = |vm: &ue_vm::Vm, o: u32, p: &str| match vm.get_prop(o, p, 0) {
        Ok(Value::Obj(r)) => r,
        _ => 0,
    };
    let mut seen: HashSet<String> = HashSet::new();
    for e in 0..pkg.exports.len() {
        if pkg.export_class_name(e) != "Conversation" {
            continue;
        }
        let name = pkg.name(pkg.exports[e].object_name).to_string();
        let c = vm.load_con_object(&format!("DeusExConText.{name}"));
        if c == 0 {
            continue;
        }
        n.conversations += 1;
        let _ = write!(out, "\n; ==== Conversation {} ({name}), owner {}\n", str_of(vm, c, "conName"), str_of(vm, c, "conOwnerName"));
        let section = |vm: &ue_vm::Vm, o: u32| vm.con_object_path(o).map(|p| p.rsplit('.').next().unwrap_or(p).to_string());
        let mut ev = obj_of(vm, c, "eventList");
        let mut guard = 0;
        while ev != 0 && guard < 100_000 {
            guard += 1;
            let class = vm.class_of(ev).map(|k| vm.reg.class(k).path.rsplit('.').next().unwrap_or("").to_string()).unwrap_or_default();
            let mut entries: Vec<(u32, &str, String)> = Vec::new();
            match class.as_str() {
                "ConEventSpeech" => {
                    let sp = obj_of(vm, ev, "conSpeech");
                    if sp != 0 {
                        entries.push((sp, "speech", format!("{} to {}", str_of(vm, ev, "speakerName"), str_of(vm, ev, "speakingToName"))));
                    }
                }
                "ConEventChoice" => {
                    let mut ch = obj_of(vm, ev, "ChoiceList");
                    let mut g = 0;
                    while ch != 0 && g < 100 {
                        entries.push((ch, "choiceText", "a choice of the player".into()));
                        ch = obj_of(vm, ch, "nextChoice");
                        g += 1;
                    }
                }
                "ConEventAddGoal" => entries.push((ev, "goalText", "a goal".into())),
                "ConEventAddNote" => entries.push((ev, "noteText", "a note".into())),
                "ConEventAddSkillPoints" => entries.push((ev, "awardMessage", "a skill point award".into())),
                _ => {}
            }
            for (o, prop, what) in entries {
                let text = str_of(vm, o, prop);
                let Some(sec) = section(vm, o) else { continue };
                if text.is_empty() || !seen.insert(sec.clone()) {
                    continue;
                }
                let _ = write!(out, "; {what}\n[{sec}]\n{prop}={}\n", quote(&text));
                n.lines += 1;
            }
            ev = obj_of(vm, ev, "nextEvent");
        }
    }
    Ok(out)
}

/// Per font of the game's script packages: the characters 32-255 it has a glyph for, and those it lacks.
fn fonts(listing: &[std::path::PathBuf], n: &mut TextExport) -> String {
    let mut out = String::from("Characters the game's fonts can draw (Latin-1, 32-255). Text in a character a font lacks is not drawn\nin that font: keep a translation to the characters of the fonts its text shows in, or replace the fonts.\n");
    for p in listing {
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("u")) {
            continue;
        }
        let Ok(pkg) = ue_package::Package::open(p) else { continue };
        let pkg_name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        for e in 0..pkg.exports.len() {
            if pkg.export_class_name(e) != "Font" {
                continue;
            }
            let Ok(font) = ue_assets::font::Font::load(&pkg, e) else { continue };
            let (mut has, mut lacks) = (String::new(), String::new());
            for code in 32u8..=255 {
                let drawn = font.glyph(code).is_some_and(|(_, g)| g.u_size > 0 && g.v_size > 0);
                if code == 32 {
                    continue;
                }
                let ch = char::from(code);
                if (0x7f..0xa0).contains(&code) {
                    continue;
                }
                if drawn {
                    has.push(ch);
                } else {
                    lacks.push(ch);
                }
            }
            let name = pkg.object_path(ue_package::ObjectRef::Export(e)).unwrap_or_default();
            let _ = write!(out, "\n{pkg_name}.{name}\n  has:   {has}\n  lacks: {lacks}\n");
            n.fonts += 1;
        }
    }
    out
}
