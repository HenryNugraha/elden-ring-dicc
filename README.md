<img src="assets/readme/header.png" alt="Damage Indicator &amp; Combat Counter" width="100%">

# DICC

**Damage Indicator & Combat Counter for Elden Ring**, solo or in co-op.

**Download:** [Nexus Mods](https://www.nexusmods.com/eldenring/mods/12115) or [GitHub](https://github.com/HenryNugraha/elden-ring-dicc/releases/latest)

## Features

- Shows total damage and DPS
- Damage sources by weapon, skill, spell, status effect and spirit ash
- Live feed of damage dealt, damage taken and heals
- Styled like the game's own HUD
- Customizable position, size, opacity and hotkey
- Automatically moves overlapping HUD elements

<img src="assets/readme/close-up.jpg" alt="Two players' damage cards with the live feed below" width="100%">

## Requirements

- Elden Ring 1.17.2 only
- [me3](https://github.com/garyttierney/me3/releases) (mod loader)

## Installation

1. In your mod folder (the one with `regulation.bin`), put `dicc.dll` in a `dll` folder
2. Add to your `.me3` profile, adjusting the path:

   ```toml
   [[natives]]
   path = "mod/dll/dicc.dll"
   ```

## How to Use

- **F6 in a fight:** full (with feed), compact (without feed) or off
- **F6 outside a fight:** show the last fight's stats
- **Settings in game:** System menu (needs ERNativeUI)
- **Settings file:** `dicc.ini`, appears next to `dicc.dll` after the first launch

<details>
<summary><b>All settings in dicc.ini</b></summary>
<br>

| Setting | Default | Values |
|---|---|---|
| `key` | `F6` | One key, with Ctrl, Shift or Alt in front if you like: `Ctrl+K`, `Page Up`, `Mouse 4` |
| `view` | `feed` | `feed` (full), `slots` (compact) or `off` |
| `position` | `top-right` | `top`, `middle` or `bottom`, then `-right` or `-left`. Or `custom` |
| `opacity` | `70` | 10 to 100 |
| `size` | `70` | 50 to 150 |
| `log` | `off` | `on` writes every hit to `dicc.log` |

**Only for `position = custom`**

| Setting | Default | Values |
|---|---|---|
| `horizontal align` | `right` | `right` or `left` |
| `vertical align` | `top` | `top` or `bottom` |
| `x` | `50` | Distance from the `horizontal align` side, in pixels of a 1080p screen |
| `y` | `300` | Distance from the `vertical align` edge, same pixels |

**Moving the game's HUD out of the way**

| Setting | Default | Values |
|---|---|---|
| `move overlapping ui` | `auto` | `auto`, or `never` to turn off all five below |
| `move debuff bars` | `auto` | `auto`, `always` or `never` |
| `move loot` | `auto` | `auto`, `always` or `never` |
| `move compass` | `auto` | `auto`, `always` or `never` |
| `move friend bars` | `auto` | `auto` or `never` |
| `move spirit ash bar` | `auto` | `auto` or `never` |

</details>

## Seamless Co-op (optional)

- Shows damage by party members if they have DICC
- Party members without DICC only show total damage (combined if there are several players)
- PVP: tested, works when both players have DICC

[Get Seamless Co-op](https://www.nexusmods.com/eldenring/mods/510)

<img src="assets/readme/co-op.jpg" alt="A co-op dragon fight with both players' damage at the top right" width="100%">

## ERNativeUI (optional)

Adds DICC's settings to the System menu. [Get ERNativeUI](https://www.nexusmods.com/eldenring/mods/10767)

*Settings page missing?*

- Load ERNativeUI first, and keep mods with a System page next to each other
- In `ERNativeUI.ini`, set `RegistrationQuietMs = 5000` and `RegistrationMaxWaitMs = 15000`

## Compatibility

- **The Convergence:** tested, works
- **Other overhauls:** untested, should work
- **Unmodded game:** untested, no icons or proper names

## Permissions

[AGPL-3.0](LICENSE). Feel free to modify, redistribute, whatever. No need to ask.

HUD images belong to FromSoftware.

<details>
<summary><b>Build from source</b></summary>
<br>

1. Install [Rust](https://rustup.rs) and the Visual Studio C++ build tools
2. Run `cargo build --release`
3. Get `dicc.dll` from `target/release`

</details>
