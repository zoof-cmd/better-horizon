# Better Horizon

Popular Fabric quality-of-life mods, ported to [Horizon](https://github.com/zoof-cmd/horizon)
(Minecraft: Java Edition 26.3 rewritten in Rust) as one native mod. Each port is a module you can
turn on or off in the mod's settings.

Not affiliated with Mojang, Microsoft or the authors of the original mods.

## Install

Download `better_horizon-<version>.hmod` from the [releases](../../releases) and put it into the
instance's `horizon-native-mods/` folder. The launcher compiles it against your Horizon build.

## Modules

See [`mod/NOTICE.md`](mod/NOTICE.md): what each module ports, from whom and under which licence.

## Building

Every push is packaged and compiled in GitHub Actions against the newest
`zoof-cmd/horizon` nightly that ships the Linux native SDK (`.github/workflows/build.yml`).
A `v*` tag publishes the `.hmod` as a release.

## Licence

GPL-3.0-or-later (`LICENSE`). Ported modules keep their original licences, listed in
`mod/NOTICE.md`; all of them are compatible with the GPL.
