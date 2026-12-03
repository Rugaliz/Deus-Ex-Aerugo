//! Language packs (`docs/MODDING.md`): a mod in `<game>/Mods/` that sets `[Engine.Engine] Language` and brings
//! `<Package>.<lang>` files and `Text/` replacements. Runs on a stand-in game folder that links to the real one
//! (`DEUSEX_DIR`), so nothing is written into the game. Its own test binary: the mod index is one per process.

use dx_play::Session;
use std::path::{Path, PathBuf};
use ue_vm::Value;

fn stand_in_game(real: &Path) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aerugo-language-game-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Mods")).unwrap();
    for sub in ["System", "Maps", "Textures", "Sounds", "Music"] {
        #[cfg(unix)]
        std::os::unix::fs::symlink(real.join(sub), dir.join(sub)).unwrap();
    }
    dir
}

/// A UTF-8 file with a byte order mark, as a modder's editor writes it.
fn put(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut b = vec![0xEF, 0xBB, 0xBF];
    b.extend_from_slice(text.as_bytes());
    std::fs::write(path, b).unwrap();
}

fn text(v: Option<Value>) -> String {
    match v {
        Some(Value::Str(s)) => s,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_language_pack_translates_classes_conversations_texts_and_menus() {
    let Some(real) = std::env::var_os("DEUSEX_DIR").map(PathBuf::from) else { return };
    let game = stand_in_game(&real);
    let pack = game.join("Mods/LanguagePack-Test");
    // the pack chooses its language; its files for that language go over the game's English key by key
    put(pack.join("System/DeusEx.ini"), "[Engine.Engine]\nLanguage=pt\n");
    put(pack.join("System/DeusEx.pt"), "[MedKit]\nItemName=\"Kit de teste\"\n");
    // another language's file in the same pack is not read
    put(pack.join("System/DeusEx.fr"), "[MedKit]\nbeltDescription=\"FRANCAIS\"\n");
    put(pack.join("System/Aerugo.pt"), "[MenuChoice_AerugoHUDScale]\nactionText=\"|&Tamanho do HUD\"\n");
    // a conversation line by its object's name; a line break written as \n
    put(pack.join("System/DeusExConText.pt"), "[ConSpeech4063]\nspeech=\"Linha de teste, \\\"citada\\\".\\nSegunda linha.\"\n");
    // a datacube's whole text, with the game's tags
    put(pack.join("Text/DeusExText/01_Email11.pt.txt"), "<P>Texto de teste \u{e7}\u{e3}o.");

    let english = Session::open(&real, "DX").unwrap();
    let mut s = Session::open(&game, "DX").unwrap();
    assert_eq!(s.vm.reg.config.as_mut().unwrap().language(), "pt");
    // a class's localised text: translated where the pack has it, the game's English where it has not
    assert_eq!(text(s.vm.default_value_of("MedKit", "ItemName", 0)), "Kit de teste");
    let mut en = english;
    assert_eq!(text(s.vm.default_value_of("MedKit", "Description", 0)), text(en.vm.default_value_of("MedKit", "Description", 0)), "untranslated: English");
    assert_eq!(text(s.vm.default_value_of("MedKit", "beltDescription", 0)), text(en.vm.default_value_of("MedKit", "beltDescription", 0)), "the French file is not read");
    // Aerugo's own menu text (MIT, translatable like the game's)
    assert_eq!(text(s.vm.default_value_of("MenuChoice_AerugoHUDScale", "actionText", 0)), "|&Tamanho do HUD");
    // a conversation line: the object's string property, quotes and line break read back
    let line = s.vm.load_con_object("DeusExConText.ConSpeech4063");
    assert_ne!(line, 0);
    assert_eq!(s.vm.get_prop(line, "speech", 0).ok(), Some(Value::Str("Linha de teste, \"citada\".\nSegunda linha.".into())));
    // the line next to it keeps the game's text
    let other = s.vm.load_con_object("DeusExConText.ConSpeech4064");
    let other_en = en.vm.load_con_object("DeusExConText.ConSpeech4064");
    assert_eq!(s.vm.get_prop(other, "speech", 0).ok(), en.vm.get_prop(other_en, "speech", 0).ok());
    // a datacube
    assert_eq!(s.vm.ext_string_text("DeusExText.01_Email11").as_deref(), Some("<P>Texto de teste \u{e7}\u{e3}o."));
    assert_ne!(en.vm.ext_string_text("DeusExText.01_Email11"), s.vm.ext_string_text("DeusExText.01_Email11"));
    std::fs::remove_dir_all(&game).unwrap();
}

/// `--export-text` writes templates that hold the game's text exactly: every hundredth conversation line of the export,
/// unquoted as a pack's value is, is the text its object has.
#[test]
fn exported_templates_read_back_as_the_game_text() {
    let Some(real) = std::env::var_os("DEUSEX_DIR").map(PathBuf::from) else { return };
    let out = std::env::temp_dir().join(format!("aerugo-text-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let n = dx_play::language::export_text(&real, &out).unwrap();
    assert!(n.lines > 10_000 && n.conversations > 1_900 && n.texts > 400 && n.int_files >= 10 && n.fonts > 10, "{n:?}");
    let con = std::fs::read(out.join("System/DeusExConText.int")).unwrap();
    let ini = ue_config::Ini::parse(&ue_config::decode(&con));
    let mut s = Session::open(&real, "DX").unwrap();
    let mut checked = 0;
    for sec in ini.sections.iter().step_by(97) {
        let (key, value) = &sec.entries[0];
        let r = s.vm.load_con_object(&format!("DeusExConText.{}", sec.name));
        let want = ue_config::unquote(value).replace("\\n", "\n");
        assert_eq!(s.vm.get_prop(r, key, 0).ok(), Some(Value::Str(want)), "[{}] {key}", sec.name);
        checked += 1;
    }
    assert!(checked > 100);
    assert!(out.join("Text/DeusExText/01_Email11.txt").exists());
    assert!(std::fs::read_to_string(out.join("fonts.txt")).unwrap().contains("DeusExUI."));
    std::fs::remove_dir_all(&out).unwrap();
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

/// The repository's example pack (`examples/LanguagePack-Portugues`, Aerugo's own menus in Portuguese) installed:
/// its texts reach the menus, the game's own stay English. Pictures of the Advanced Graphics screen; needs a Vulkan
/// device.
#[test]
#[ignore]
fn shots_of_the_example_language_pack() {
    let Some(real) = std::env::var_os("DEUSEX_DIR").map(PathBuf::from) else { return };
    let game = stand_in_game(&real).with_extension("example");
    let _ = std::fs::remove_dir_all(&game);
    std::fs::create_dir_all(game.join("Mods")).unwrap();
    for sub in ["System", "Maps", "Textures", "Sounds", "Music"] {
        #[cfg(unix)]
        std::os::unix::fs::symlink(real.join(sub), game.join(sub)).unwrap();
    }
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/LanguagePack-Portugues"), &game.join("Mods/LanguagePack-Portugues"));
    let mut s = Session::open(&game, "DX").unwrap();
    assert_eq!(text(s.vm.default_value_of("MenuScreenAerugoGraphics", "Title", 0)), "Gráficos Avançados");
    assert_eq!(text(s.vm.default_value_of("MenuChoice_AerugoAntiAliasing", "enumText", 1)), "2x", "untranslated: English");
    s.exec("ShowMainMenu");
    for _ in 0..3 {
        s.step_bound(1.0 / 30.0);
    }
    assert!(s.open_menu_screen("MenuScreenAerugoGraphics"));
    for _ in 0..3 {
        s.step_bound(1.0 / 30.0);
    }
    let mut r = None;
    let img = s.render_vk(&mut r, 1280, 720).unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../out/screenshots");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("language_pack_pt_graphics.png"), dx_soft::png(img.width, img.height, &img.rgba)).unwrap();
    r.take().unwrap().destroy();
    std::fs::remove_dir_all(&game).unwrap();
}
