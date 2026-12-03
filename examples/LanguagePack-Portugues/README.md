# Example language pack: Portuguese (Aerugo's menus)

A complete, small language pack, made as [`docs/MODDING.md`](../../docs/MODDING.md#5-language-packs) describes. It
translates Aerugo's own menus (Advanced Graphics, HUD Size, Vertical Sync and the rest) into Portuguese (Portugal); the
game's own text stays English. MIT licence, like Aerugo.

- `System/DeusEx.ini` chooses the language: `[Engine.Engine] Language=pt`.
- `System/Aerugo.pt` holds the translation: the template `System/Aerugo.int` that `deus_ex_aerugo --export-text`
  writes, renamed and translated. Keys it leaves out (the `2x`, `4x` of a list) keep the English.

To try it, copy this folder into the `Mods` folder of your Deus Ex folder and start the game; open *Settings*, then
*Display*, then *Advanced Graphics*. To switch it off, rename it to start with `_`.
