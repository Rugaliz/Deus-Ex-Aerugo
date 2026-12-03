# Modding Deus Ex Aerugo

Aerugo runs the game's own files and lays mods over them without changing anything in your game folder. This guide
covers every kind of mod Aerugo takes: packages and settings, textures, models, and translations (language packs).

**Contents**

1. [The Mods folder](#1-the-mods-folder)
2. [Packages and settings](#2-packages-and-settings)
3. [Textures](#3-textures)
4. [Models and the mod kit](#4-models-and-the-mod-kit)
5. [Language packs](#5-language-packs)
6. [What does not work](#6-what-does-not-work)

## 1. The Mods folder

Make a folder called **`Mods`** inside your Deus Ex folder (the one with `System` and `Maps`) and put each mod in it,
as a **folder** or as a **`.zip` file**. Nothing is installed and nothing in the game folder is overwritten: Aerugo
reads the mods every time it starts.

- **Order:** mods apply in alphabetical order of their names, and a later mod wins over an earlier one where both
  change the same thing. Put a number in front of a name to set the order (`10-Textures`, `20-MyFixes`).
- **Switching a mod off:** start its name with `_` (`_LanguagePack-Portugues`). Delete or rename it back to switch it
  on again. Changes take effect the next time the game starts.
- **Inside a mod**, folders are optional and only used where this guide says so; a mod can mix any of the files below.
- The game's log (`deusex.log` in your save folder: `%APPDATA%\deus-ex-aerugo` on Windows, `~/.config/deus-ex-aerugo`
  on Linux) lists the mods it found and what each provides, on a line starting with `mods:`.

| What | File in the mod | Section |
|---|---|---|
| Packages: textures, sounds, music, scripts, models, maps | `<Name>.utx`, `.uax`, `.umx`, `.u`, `.dx`, ... | [2](#2-packages-and-settings) |
| Settings | `DeusEx.ini`, `User.ini`, ... | [2](#2-packages-and-settings) |
| A texture's picture | `Textures/<Package>/<Group>/<Name>.png` | [3](#3-textures) |
| A model's shape | `Meshes/<Package>/<Name>.aemesh` | [4](#4-models-and-the-mod-kit) |
| Text of the menus, items, characters, conversations | `<Package>.int` or `<Package>.<language>` | [5](#5-language-packs) |
| A book, datacube or email | `Text/<Package>/<Name>.txt` or `<Name>.<language>.txt` | [5](#5-language-packs) |

## 2. Packages and settings

- **Deus Ex packages** (`.utx` texture packs, `.u` script and model packages, `.uax` sounds, `.umx` music, `.dx`
  maps) replace the game's file of the same name, or add new ones: an added map can be travelled to, an added script
  package brings its classes.
- **Settings** a mod needs come as its own `DeusEx.ini` or `User.ini` (only the keys it changes). They go on top of the
  game's, and your own settings still win over every mod's.

## 3. Textures

A PNG of any size, placed at `Textures/<Package>/<Group>/<Name>.png` inside a mod, replaces the picture of that
texture; the game keeps the texture's original size for its maths, only the picture changes (upscaled packs work).

To get every texture of the game already named that way, run this in the game folder:

```
deus_ex_aerugo --export-textures <folder>
```

Edit or upscale what you like and put the result (from `Textures/` down) in a mod.

## 4. Models and the mod kit

A model edited with the mod kit, placed at `Meshes/<Package>/<Name>.aemesh` inside a mod, replaces that model's shape
(for example `Meshes/DeusExDeco/CrateUnbreakableLarge.aemesh` for the large metal crate). The model keeps its
animations, textures and everything the game does with it; only its vertices and faces change, in every animation
frame. A replacement whose number of animation frames does not match the game's is left out (the log says why).

**`deusex-modkit`** (`deusex-modkit.exe` on Windows; it comes with Aerugo, put it next to `deus_ex_aerugo`) shows, exports and
re-imports the game's models and textures. It reads your game folder and never writes into it.

- **`deusex-modkit`** opens the viewer: type in the search box and click a model (M) or texture (T) in the list (or
  browse with the arrow keys; what you pick opens at once), with filters for models and textures. A model plays its
  animations; the panel on the right lists its sequences, the textures the game gives it (click a character or item
  using it to switch skins) and its texture slots (click one to look at it). Drag with the mouse to look around,
  right-drag to turn around the model, wheel or W/A/S/D/Q/E to move. The buttons above the picture export (glTF, the
  current frame as OBJ, or a texture as PNG), open the export folder, play and step frames, show a weapon in your
  hands as the game places it, show the `Mods` folder's replacement, and mark back faces and open edges; every button
  has a key too. *Text -* / *Text +* (or Ctrl and the wheel) change the size of the text and buttons.
- **`deusex-modkit export <model>`** writes the model as **glTF 2.0** (Blender and most 3D tools open it) with its
  textures as PNG: every animation frame is a shape key (`frame_000`, ...) and every animation a clip of its own.
  `export-obj <model> --frame N` writes one frame as OBJ instead; `export-texture <texture>` writes a texture as PNG at
  the path a mod uses (`Textures/<Package>/<Group>/<Name>.png`).
- **`deusex-modkit import <file.glb> --mod Mods/MyMod`** turns the edited model back into a mod
  (`Mods/MyMod/Meshes/<Package>/<Name>.aemesh`). Keep the shape keys when exporting from Blender (glTF, *Shape Keys*
  on, the default). Vertices you add that do not move in any shape key follow the nearest original face in every
  frame, so new parts move with the model. A material's name gives its texture slot and surface (`slot0`,
  `slot1-masked`, as the export names them).

`deusex-modkit --help` lists everything (searching, pictures of a model from any angle, and more).

## 5. Language packs

A language pack translates the game's text: the menus, item names and descriptions, the HUD's messages, the
conversations' subtitles and choices, goals and notes, and the books, datacubes and emails. It is an ordinary mod:
text files in a folder or zip in `Mods`. The voices stay English (turn on *Subtitles* in Game Options).

### 5.1 Quick start

1. **Export the templates** from your own copy of the game. In the game folder:
   ```
   deus_ex_aerugo --export-text Translation
   ```
   This writes, into the folder `Translation`:
   - `System/<Package>.int`: every text file of the game (menus, items, characters, the HUD), as UTF-8;
   - `System/Aerugo.int`: Aerugo's own menus (Advanced Graphics, HUD Size and the rest);
   - `System/DeusExConText.int`: every line of every conversation (about 10 800), each marked with its conversation,
     who speaks and to whom;
   - `Text/DeusExText/<Name>.txt`: every book, datacube, newspaper, bulletin and email (about 490);
   - `fonts.txt`: which characters each of the game's fonts can draw (see [5.7](#57-characters-and-fonts)).
2. **Pick a language code**: a short word, lower case, for example `pt`, `ptbr`, `pl`, `cs`. The game's own English
   is `int`; the official translations of 2000 used `det` (German), `frt` (French), `itt` (Italian), `est` (Spanish).
3. **Make the pack:** a folder `Mods/LanguagePack-<YourLanguage>`, with a `System/DeusEx.ini` that chooses the
   language:
   ```ini
   [Engine.Engine]
   Language=pt
   ```
4. **Translate** the templates you want, rename each `<Package>.int` to `<Package>.<code>` (`DeusEx.pt`,
   `DeusExConText.pt`, `Aerugo.pt`) and each book `<Name>.txt` to `<Name>.<code>.txt`, and put them in the pack at the
   same places (`System/...`, `Text/DeusExText/...`).
5. **Start the game.** Everything you translated shows in your language; everything you did not stays English, key
   by key, so a pack can be tried while it is still partial.

The repository has a complete small example: [`examples/LanguagePack-Portugues`](../examples/LanguagePack-Portugues)
translates Aerugo's own menus into Portuguese (copy the folder into `Mods` to see it).

### 5.2 How the language is chosen

- Aerugo reads `[Engine.Engine] Language` from `DeusEx.ini` (the game's, then every mod's, then your own settings
  file in your save folder). Unset, or `int`, means the game's English.
- For each package it reads `<Package>.int` and then `<Package>.<code>`, the game's file first and then every mod's
  in order: a later file wins for each key it has, and any key no file translates keeps the game's English.
- Several language packs can be installed at once; only the files of the chosen language are read. To switch, change
  `Language` in your own `DeusEx.ini` (in your save folder), or switch the other packs off with `_`.
- A pack that keeps the name `.int` instead of a language code replaces the English directly, whatever `Language` is.
  That is simpler for a pack meant to be the only one, but it cannot be switched by `Language`.

### 5.3 Text files (`.int` and `.<code>`)

The game's own format: sections in square brackets and `Key=Value` lines.

```ini
; a comment: a line starting with ;
[MedKit]
ItemName="Example name"
Description="First line.|n|nA paragraph after an empty line."
beltDescription="EXAMPLE"
```

- **Sections** are named after a class (`[MedKit]`) or, for conversations, after an object (see 5.4). Keep them and
  the keys exactly; only translate the values. Keys and sections are not case-sensitive.
- **Values** may be in quotes (recommended: keeps spaces at the ends). Inside quotes, `\"` is a quote and `\\` a
  backslash. A key with an index (`enumText[2]=`) is one entry of a list: translate each.
- **Line breaks:** the game's own `.int` texts use `|n` (item descriptions, `|n|n` for an empty line). Keep those.
  Conversation lines use `\n` (5.4).
- **Accelerators:** in menu labels, `|&` marks the next letter as the key of that entry (`"|&Gráficos Avançados..."`,
  the G is underlined). Choose a letter of your translation; each entry of a screen should have its own.
- **Placeholders** such as `%s` or `%d` are filled in by the game: keep them, in the place your language needs them.
- **Encoding:** save as UTF-8 (with or without byte order mark) or UTF-16; plain Latin-1 is read too. See 5.7 for
  which characters can show.
- Character names (`FamiliarName`, `UnfamiliarName`) are class texts too, in the `.int` of the package of the class:
  for example `[JCDentonMale]` in `DeusEx.int`, and the characters of `DeusExCharacters` in a new file
  `DeusExCharacters.<code>` (the game ships none; your file is read all the same). `--export-text` writes only the
  files the game has, so for such a package start a new file with the sections you need.

### 5.4 Conversations

Every line of a conversation is an object of the package `DeusExConText`, with its own name, and a translation gives
that object its text: a section named after the object, in `DeusExConText.<code>`. The template has one section for
each line the player can see, with a comment above it:

```ini
; ==== Conversation ExampleConversation (Conversation12), owner ExampleOwner
; ExampleSpeaker to JCDenton
[ConSpeech123]
speech="A spoken line."
; a choice of the player
[ConChoice45]
choiceText="What the player can answer."
; a goal
[ConEventAddGoal67]
goalText="A goal added to the goals screen."
```

(The names, numbers and text above are made up for the example; the template has the real ones.)

- `speech` is a spoken line (the subtitle), `choiceText` an answer the player picks, `goalText` a goal, `noteText` a
  note, `awardMessage` the message of a skill point award.
- A line break inside a line is `\n`; `\"` and `\\` as in 5.3.
- Delete the sections you do not translate, or leave them: an untranslated section keeps the English either way.
- The speakers' names come from the characters' classes (5.3), not from these files.

### 5.5 Books, datacubes and emails

Each is a text file of its own: `Text/DeusExText/<Name>.<code>.txt` in the pack (a template `Text/DeusExText/
<Name>.txt` renamed), with the whole text translated. Keep the game's tags, which give the layout:

| Tag | Meaning |
|---|---|
| `<P>` | a new paragraph (a line break) |
| `<NP>` | a new page |
| `<B>`...`</B>`, `<I>`...`</I>`, `<U>`...`</U>` | bold, italic, underlined |
| `<DC=r,g,b>`, `<C=r,g,b>`...`</C>` | the colour of the text |
| `<JL>`, `<JC>`, `<JR>` | text aligned left, centred, right |
| `<COMMENT>`...`</COMMENT>` | a note for writers; not shown (no need to translate) |
| `<PLAYERNAME>`, `<PLAYERFIRSTNAME>` | the player's name, filled in by the game |
| `<NOTE>`...`</NOTE>`, `<GOAL=name>`...`</GOAL>` | a note or goal the text gives the player: translate the text between, keep the name |
| `<G=...>`, `<F=...>`, `<L=...>` | a picture, a font, a label: keep as they are |

The lists of emails and bulletins on computers are files whose names end in `Menu` (`03_BulletinMenu`,
`05_EmailMenu_<user>`): one line per message, `<EMAIL=name,subject,from,to,cc>` or `<FILE=name,title>`. Keep the
first part (`name`, the file the entry opens), translate the subject or title; the sender and receivers are user
names shown as they are.

### 5.6 Other objects

The mechanism of 5.4 works for any object of any package: a section named after the object, in `<Package>.<code>`,
gives its string properties (the property name as the key). A map's actors are objects of the map's package, so a
name or a text placed on one actor in a map can be translated in `<MapName>.<code>` (for example
`01_NYC_UNATCOIsland.pt`, section named after the actor). Only text (string) properties are taken from these files.

### 5.7 Characters and fonts

The game's fonts are bitmaps of the Latin-1 character set: the Western European letters (`á é í ó ú à è ç ñ ã õ â ê ô
ü ß ...`) are there in the fonts of the menus, the conversations and the HUD, but not every font has every character,
and characters outside Latin-1 (Polish `ą ł ż`, Czech `č ř`, Cyrillic, Greek, Asian scripts) are in none. A character a
font lacks is simply not drawn in that font.

`fonts.txt` (written by `--export-text`) lists, for each font, the characters it has and those it lacks. Worth knowing:

- The computer screens' fonts (`FontComputer8x20_*`, `FontSansSerif_8*`), the location font (`FontFixedWidthLocation`)
  and the large title fonts (`FontTitleLarge`, `FontMenuExtraLarge`) have no accented letters: on computers and in
  those titles, write without accents.
- In the small font of the help lines, `ã` and `â` have no accent mark (they show as `a`).
- The game's fonts had the pictures of `â` and `Â` swapped (a lowercase `â` showed as a capital); Aerugo puts them back
  in every font where it can tell.

Languages beyond Latin-1 need new fonts with more characters; Aerugo cannot load those yet.

### 5.8 Space

The game's boxes have a fixed size, and translations are often longer than English:

- **Help lines** at the bottom of the settings screens hold two lines, about 140 characters; a third line is cut.
- **Menu buttons and value boxes** hold what fits in them; shorten what does not (abbreviations are common in
  translated games).
- **Subtitles** and **books** wrap, so their length does not matter.

### 5.9 Trying a pack

- Start the game with the pack in `Mods`; look at the screens you translated. Text a font cannot draw (5.7) and text
  that does not fit (5.8) show at once.
- To compare with the English, switch the pack off (`_` in front of its name) or set `Language=int` in your own
  `DeusEx.ini`.
- The log's `mods:` line names the pack and counts its book and datacube texts.

### 5.10 Sharing a translation

Aerugo's own texts (`Aerugo.int`, the example pack) are under the MIT licence, like the rest of Aerugo: translate and
share them freely.

The game's texts (menus, items, conversations, books) belong to their rights holder (Square Enix). The templates
`--export-text` writes contain them, so they are for your own work, not for sharing as they are. A translation of
them is a derivative of that text: sharing one is your decision and your responsibility, under the laws that apply to
you. Aerugo does not host, ship or license translations of the game's text.

## 6. What does not work

- Mods that come with their own `.exe` or `.dll` files (launchers, renderers) do not apply to Aerugo.
- Big mods that change the game's scripts should work, but have not been tested yet.
