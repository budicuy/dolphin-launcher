# Asset Attribution & Licenses

## Icons (`assets/icons/`)
- **`hyperx-logo.svg`**: Original geometric mark created for HyperX Gaming Launcher (MIT License).
- **`bell.svg`, `check.svg`, `copy.svg`, `cpu.svg`, `download.svg`, `folder.svg`, `menu.svg`, `pause.svg`, `play.svg`, `plus.svg`, `refresh.svg` (`refresh-cw.svg`), `settings.svg`, `trash.svg`, `user.svg`, `x.svg`**:
  - Source: [Lucide Icons](https://github.com/lucide-icons/lucide)
  - License: ISC License

## Fonts (`assets/fonts/`)
- **`Inter-Regular.ttf`, `Inter-Medium.ttf`, `Inter-SemiBold.ttf`, `Inter-Bold.ttf`**:
  - Family: `Inter`
  - Source: [rsms/inter](https://github.com/rsms/inter) via Google Fonts (`fonts.gstatic.com`)
  - License: SIL Open Font License 1.1 (OFL-1.1)
- **`JetBrainsMono-Regular.ttf`, `JetBrainsMono-SemiBold.ttf`, `JetBrainsMono-Bold.ttf`**:
  - Family: `JetBrains Mono`
  - Source: [JetBrains/JetBrainsMono](https://github.com/JetBrains/JetBrainsMono) via Google Fonts (`fonts.gstatic.com`)
  - License: SIL Open Font License 1.1 (OFL-1.1)

## Game Icons (`assets/game_icons/`)

- **`assets/game_icons/genshin.png`** (`96x96`): Official *Genshin Impact* game icon sourced via public `TwintailTeam/game-manifests` (`hk4e_global`) `assets.game_icon`.
- **`assets/game_icons/hsr.png`** (`96x96`): Official *Honkai: Star Rail* game icon sourced via public `TwintailTeam/game-manifests` (`hkrpg_global`) `assets.game_icon`.
- **`assets/game_icons/zzz.png`** (`96x96`): Official *Zenless Zone Zero* game icon sourced via public `TwintailTeam/game-manifests` (`nap_global`) `assets.game_icon`.
- **`assets/game_icons/wuwa.png`** (`128x128`): Official *Wuthering Waves* game icon sourced via public `TwintailTeam/game-manifests` (`wuwa_global`) `assets.game_icon`, downscaled with `LANCZOS`.

## Embedded Sidecar Binaries (`assets/bin/`)

- **`assets/bin/ffmpeg-linux-x86_64.zst`**: Minimal FFmpeg 7.1.1 build (`scripts/build-minimal-ffmpeg.sh`) built without GPL components (`mov`/`matroska`, `h264`/`hevc`/`vp8`/`vp9`/`av1`, `scale`/`crop`/`fps`/`format`, `rawvideo`) under **LGPL-2.1-or-later** ([ffmpeg.org](https://ffmpeg.org)).
