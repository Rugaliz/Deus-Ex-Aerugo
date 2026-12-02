# Deus Ex Aerugo

A new engine for **Deus Ex** (2000) that lets you play the original game on today's Windows and Linux PCs. You keep
your own copy of the game; Aerugo only replaces the old program that runs it. Missions, characters, story and
gameplay are the original's, because Aerugo runs the game's own scripts and data; the few things it repairs are
[listed below](#fixes-to-the-original-game).

> **Version 1.0. The whole game is playable from start to finish**: the intro, the training, every mission and all
> three endings have been played through, and most of the bugs found on the way are fixed. If you find one, please tell
> us in the [issues](https://github.com/Rugaliz/Deus-Ex-Aerugo/issues).

## What you get

- **Runs on modern systems.** A native Windows 10/11 and Linux program. No compatibility patches, no Wine, nothing
  else to install: one small file.
- **Any screen.** Your monitor's own resolution, including widescreen and ultrawide (16:9, 21:9, 32:9), never a
  stretched picture. The field of view starts as the original's; set it in *Display*, and choose *Wide Screen View:
  Wider* in *Advanced Graphics* to see more at the sides on wide screens.
- **Smooth and fast.** Hundreds of frames per second on a modern PC (well over a thousand on a recent one), ready for
  high refresh rate monitors. The picture is drawn on a thread of its own while the game runs the next moment, which
  keeps the frame rate steady on slower PCs and laptops too. Choose how vertical sync works (off, on, adaptive for
  FreeSync/G-Sync, fast) and set a frame rate limit (*Auto*: your monitor's refresh rate).
- **A sharper, smoother picture.** Every texture and effect at full quality, plus modern options in *Display →
  Advanced Graphics*: anisotropic texture filtering, anti-aliasing (MSAA, with smooth grates and fences), modern colour
  precision (10 bits per channel for the scene and its lighting, which is computed without the original's roundings:
  no banding in fog and dark areas, no colour steps on dimly lit walls), smooth lightmap shadows and per-pixel lighting on characters
  and objects; on graphics cards with ray tracing, ray-traced shadows of characters, objects, trees and doors (which
  replace the characters' round blob shadows) and ray-traced ambient occlusion; a subtle bloom (a soft glow around
  lamps and light strips, off unless you turn it on). A field-of-view
  setting, a HUD size slider (Game Options; the HUD shows over the paused game while you move it), and how many blood
  stains, bullet holes and scorch marks stay. Each option can be set back to the original
  look.
- **Quicker conversations.** Pick a dialogue choice with the number keys `1` to `9`, as well as with the mouse.
- **Play with a controller.** Any pad SDL knows works, in play and in every screen: the left stick moves the cursor in
  menus, the inventory and keypads (see *Playing with a controller* below).
- **Precise mouse aiming.** Tell the game your mouse's DPI, and the sensitivity slider shows how far you move the
  mouse for a full turn, so aiming feels the same on any mouse.
- **Better sound.** More sound channels than the original's 16, so sounds no longer cut each other off, at your
  system's own audio quality, and a loudness control (*Sound* settings) that keeps rooms full of machines from getting
  too loud; *Original* mixes as the original game. A dialogue line cut short (skipped, or ended by the next) fades out
  instead of clicking. The original's sound and music engine is recreated faithfully.
- **The original's bugs fixed.** Defects of the original game and its maps that get in the way of playing or break the
  story are fixed; everything else plays exactly as the original (see *Fixes to the original game* below).
- **Your saves last.** Every version of Aerugo loads the saves of the versions before it (from 0.3.0 on), and a game
  saved by the original can be continued (`--import-save`, see *How to install*).
- **Leaves your game alone.** Settings and saves go to your user folder, never into the game folder, so the original
  game keeps working side by side.
- **Easy mods.** Drop texture packs, models and other mods into a `Mods` folder as zip files; no installers, no
  overwritten game files. A mod kit to view, export and re-import the game's models and textures comes with it.

Aerugo plays the single player game only; *Multiplayer* is greyed out in the main menu.

## Playing with a controller

Plug it in at any time; nothing has to be turned on. The names are an Xbox pad's.

| | In play | In menus and screens |
|---|---|---|
| Left stick | Walk | Move the cursor |
| Right stick | Look | Scroll |
| D-pad | Up: inventory, down: augmentations, left and right: lean | Move from button to button (hold to repeat) |
| A | Jump | Click, or press the chosen button; next line of a conversation |
| B | Crouch | Back |
| X | Reload | Right mouse button |
| Y | Use, pick up, talk | Next group of buttons |
| Bumpers | Next and previous belt item | Next and previous data vault screen (inventory, health, ...) |
| Right trigger | Fire | Click |
| Left trigger | Put the item in hand away | Right mouse button |
| Left and right stick pressed | Walk or run, scope | |
| Back, Start | Goals, menu | Back |

In a text field (a computer's login, say) the d-pad writes: right adds a letter, up and down change it, left takes it
away, and A confirms. The buttons for play can be changed in *Settings → Keyboard/Mouse*. If you have changed keys there
before, your own layout stays as it is.

## Fixes to the original game

Aerugo runs the game's own scripts and maps as they shipped, so the game plays as the original, quirks included. Where
the original or its data has a defect that gets in the way of playing, Aerugo fixes it, always after checking that the
original game really does it:

- **Missing rooms and doors.** Some maps shipped with broken culling data that made the original skip whole rooms and
  doors from most angles (the Hong Kong Helibase's corridor door and stairs room). Aerugo draws them.
- **See-through rock under water.** Some underwater walls have no surface, so you saw through the rock to the far end
  of the canal (Hong Kong's Wan Chai canal). Aerugo gives them one.
- **Clicks between dialogue lines.** A line cut short (skipped, or still sounding when the next one starts) stopped
  mid-wave and clicked. It now fades out over a few milliseconds.
- **The weapon in your hands could vanish for good** after you changed the field of view and then used a scope or
  binoculars, took drugs or loaded a game. The field of view now always comes back to your setting.
- **Poison gas from a burst barrel.** A barrel broken by its first hit let out gas that belonged to nobody, so the
  people in it lost health but never reacted (no pain, no anger, no running away). The gas now belongs to whoever broke
  the barrel, as the game's own code intends.
- **UNATCO troopers with knives in Battery Park.** The map gives its troopers a pistol and rifle ammunition instead of
  their assault rifle, so after the pistol's six rounds they fought with the combat knife. They carry their rifles.
- **Ford Schick never came back.** Rescue him from the sewers in mission 2 and he should wait for you at the Smuggler's
  later on; the game forgot the rescue at the end of mission 2, so he never appeared, and the augmentation upgrade he
  brings you was written under a wrong name, so it could not be given. He is there, and he gives it.
- **Blamed for the troopers' kills at Castle Clinton.** The game decides whether JC slaughtered the terrorists in the
  fort as soon as two of them are dead, whoever killed them, so the UNATCO troopers' shots made everyone treat JC as a
  butcher. Only JC's own kills count now.
- **Paul lost after you saved him.** In the 'Ton, if Paul made it out through the lobby and you then left by the
  window, the game still removed him from the MJ12 lab (and his body, since he was not dead): he was simply gone, while
  the rest of the game counted him alive. He is in the lab.
- **Maggie Chow's display case never opened.** The case with the Buddha statue in her flat is the secret way to the
  hidden corridor behind it, but the map shipped with the Game of the Year edition lost its movement, so it stayed
  shut for you and for everyone walking that way. It sinks into the floor again, statue and all.
- **Bob Page could be killed in Hong Kong.** In the MJ12 lab under VersaLife the map left him mortal, so he could die
  there although the story has him speak to you again later. He cannot be harmed there now.
- **The Universal Constructor's self-destruct could be undone.** Entering its code a second time ran the sequence
  again and switched its hazards back off (the electricity, the moving parts, the warning lights). It runs once.
- **No music on the last visit to Hell's Kitchen.** The maps of the Game of the Year edition are older than the first
  release's, and this one was made before its music: the track the game ships for it was never played. It plays.
- **The wrong picture in the Paris metro.** The guard shack's datacube gave the catacombs picture you already had
  instead of the metro map. It gives the map.
- **Skill awards that paid again and again.** Some awards meant to pay once could be set off repeatedly (the known
  infinite skill point loops). A once-only award pays once.
- **Unconscious bodies that could not die.** A knocked-out body that was shot, blown up or burnt was torn apart but
  still counted as alive in the mission scripts, and one that fell into water never drowned. Both now die.
- **The hazmat suit let fire, electricity and EMP through.** Its description promises protection from them, but it
  only reduced gas, radiation and poison. It reduces all of them.
- **A carried object thrown at the person you talk to.** Starting a conversation while carrying something threw it
  forward, into their face (the TNT crate and Gunther). It is set down.
- **Aggressive Defense destroyed darts, knives and fire.** It is described as detonating missiles and grenades, and
  the game marks every other projectile to be left alone, but single player ignored that mark. It leaves them alone.
- **Free skill points from the pistol.** On the new game screen the pistol starts trained for nothing, but downgrading
  it refunded a trained level's price. It cannot go below trained there; a level bought on the screen can still be
  taken back.
- **No subtitles in the intro and the endings on wide screens.** The cutscenes show their subtitles in the lower black
  bar of a 16:9 letterbox, which has no height on a 16:9 or wider screen, so they were gone. There they now show in a
  dark box over the picture, as in the game's other conversations; 4:3 screens keep the bars.

## How to install

You need:
- **Deus Ex: Game of the Year Edition** from Steam or GOG, installed.
- A 64-bit **Windows 10/11** or **Linux** PC.
- A graphics card with **Vulkan 1.3**: almost any card from 2016 or later, with an up-to-date driver. The ray-traced
  options also need a card with ray tracing (NVIDIA RTX, AMD RX 6000 or newer, Intel Arc).
- On Linux, glibc 2.34 or newer (Ubuntu 22.04, Debian 12, Fedora 35 or later).

Then:
1. Download the file for your system from the [releases page](https://github.com/Rugaliz/Deus-Ex-Aerugo/releases):
   the `.zip` for Windows, the `.tar.gz` for Linux.
2. Open your Deus Ex folder, the one that contains `System` and `Maps`. On Steam: right-click Deus Ex in your library,
   then *Manage* → *Browse local files*. On GOG Galaxy: *More* → *Manage installation* → *Show folder*.
3. Unpack the download and copy **`deus_ex_aerugo.exe`** (Windows) or **`deus_ex_aerugo`** (Linux) into that folder. If
   you want the mod kit, put `deusex-modkit` beside it.
4. Double-click it to play (on Linux you can also run `./deus_ex_aerugo` in that folder). Windows may warn that the program is
   from an unknown publisher (it is not code-signed): choose *More info* → *Run anyway*.

**Updating:** copy the new file over the old one; your settings and saves stay. Up to 1.0 RC2 the program was called
`deusex` (`deusex.exe`): delete that file, and point shortcuts and Steam launch options at the new name.

Your settings and saves are kept in `%APPDATA%\deus-ex-aerugo` (Windows) or `~/.config/deus-ex-aerugo` (Linux). To
uninstall, delete the file you copied, and that folder if you want your saves gone too. That folder also holds
`deusex.log` (your graphics card, driver, the levels visited and any errors) and `deusex.previous.log` (the run
before): please attach them to bug reports. After a crash, attach `deusex.previous.log` if you started the game again.

Extras, from a command prompt in the game folder: `deus_ex_aerugo --windowed` plays in a window, `deus_ex_aerugo --size 1920x1080`
sets its size, and `deus_ex_aerugo --import-save "Save/Save0001/<map>.dxs"` continues a game saved by the original.

## Mods

Make a folder called **`Mods`** inside your Deus Ex folder and put each mod in it, as a `.zip` file or as a folder.
Mods are applied in alphabetical order, and a later one wins over an earlier one (put a number in front of a name to
change the order). To switch a mod off without deleting it, start its name with `_`.

- **Mods made as Deus Ex packages** (`.utx` texture packs, `.u` script and model packages, `.dx` maps): replace the
  game's file of the same name, or add new ones. Settings a mod needs can come as its own `DeusEx.ini` or `User.ini`,
  which go on top of the game's.
- **Your own textures:** a PNG of any size, placed at `Textures/<Package>/<Group>/<Name>.png` inside the mod, replaces
  that texture. To get every texture of the game already named that way, run `deus_ex_aerugo --export-textures <folder>` in
  the game folder, edit or upscale what you like, and put the result in `Mods`.
- **Your own models:** a model edited with the mod kit (below), placed at `Meshes/<Package>/<Name>.aemesh` inside the
  mod, replaces that model's shape (for example `Meshes/DeusExDeco/CrateUnbreakableLarge.aemesh` for the large metal
  crate). The model keeps its animations, textures and everything the game does with it; only its vertices and faces change, in
  every animation frame. A replacement whose number of animation frames does not match the game's is left out (the
  game writes why in its log).

Mods that come with their own `.exe` or `.dll` files (launchers, renderers) do not apply to Aerugo. Big mods that
change the game's scripts should work too, but have not been tested yet.

### The mod kit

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

## How to build it yourself

Install [Rust](https://rustup.rs) and a few build tools; then one script does the rest. The result lands in `dist/`;
copy it into your Deus Ex folder as in step 3 above.

**Windows:** install Rust, [Visual Studio Build Tools](https://visualstudio.microsoft.com/downloads/) (choose
*Desktop development with C++*) and the [Vulkan SDK](https://vulkan.lunarg.com). Then, in PowerShell in this folder:

```
.\scripts\build-windows.ps1
```

**Linux:** install the packages for your distribution, then Rust, then run the build script in this folder.

Arch Linux:

```
sudo pacman -S rustup sdl3 shaderc cmake vulkan-icd-loader
rustup default stable
```

Ubuntu 22.04 / 24.04 (Ubuntu has no SDL3 package yet, so the script builds it into the game; that is what the
longer list is for):

```
sudo apt install build-essential curl cmake pkg-config glslang-tools spirv-tools \
  libx11-dev libxext-dev libxrandr-dev libxcursor-dev libxi-dev libxss-dev libxfixes-dev libxtst-dev \
  libxkbcommon-dev libwayland-dev wayland-protocols libdecor-0-dev libegl-dev libgl-dev libdrm-dev libgbm-dev \
  libasound2-dev libpulse-dev libpipewire-0.3-dev libdbus-1-dev libudev-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source ~/.cargo/env
```

Then, on either:

```
scripts/build.sh
```

**Any Linux with Podman or Docker** (builds both the Linux and the Windows version; nothing else to install):

```
scripts/release.sh
```

The scripts can also copy the result for you: `scripts/build.sh --install "/path/to/Deus Ex"` or
`.\scripts\build-windows.ps1 -Install "C:\path\to\Deus Ex"`. A Windows version can be built on Linux too, with
`scripts/build-windows.sh` (needs MinGW-w64 and CMake).

<details>
<summary>For developers</summary>

Written in Rust, with Vulkan for graphics and SDL3 for the window, input and sound. Every engine function the game
relies on is ported from the original program and checked against it.

| Crate | What it does |
|---|---|
| `ue-math` | The engine maths the other crates share: vector helpers and the sine table |
| `ue-package` | Unreal Engine 1 package files (`.u`, `.dx`, `.utx`, ...) |
| `ue-registry` | Classes, properties, functions, states and defaults of the script packages |
| `ue-assets` | Textures, palettes, meshes, sounds, music, fonts and levels |
| `ue-config` | Ini files and localised text, with a per-user layer that is the only one ever written |
| `ue-bsp` | Collision against the world |
| `ue-vm` | The UnrealScript virtual machine and the engine's native functions, physics, AI and UI |
| `dx-vis` | The original renderer's visibility pass |
| `dx-light` | Lightmaps, built from the maps' stored shadow data like the original at load time |
| `dx-fractal` | Procedural textures (water, fire, ice) |
| `dx-soft` | A CPU reference renderer used to check geometry and texture mapping |
| `dx-vk` | The Vulkan renderer |
| `dx-audio` | Sound decoding, the positional mixer, tracker music and the output device |
| `dx-input` | Key bindings, aliases and input processing |
| `dx-play` | The game executable, `deus_ex_aerugo` |
| `aerugo-modkit` | `deusex-modkit`: shows and exports the game's models and textures, turns edited models into mods |

`aerugo/` holds the engine's own small UnrealScript package (the extra settings menus), built into the executable.
Tests run against your game data: `DEUSEX_DIR="/path/to/Deus Ex" cargo test --release` (without `DEUSEX_DIR` the
tests that need it are skipped).

</details>

## Legal

MIT licensed (see `LICENSE`). Deus Ex is a trademark of its owners; this project is not affiliated with or endorsed by
them. It contains no code, scripts or assets of the original game: everything the game needs is read from your own
copy.
