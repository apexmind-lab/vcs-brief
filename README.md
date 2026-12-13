# vcs-brief

Deterministic, strictly read-only CLI and `agent-loadout` Pack for:

- `vcs-brief git`: 1-shot local git working-tree orientation (branch, HEAD, upstream, operation state, conflicts, diff-stat, automatic feature-branch `branch_diff`, recent commits)
- `vcs-brief pr`: 1-shot GitHub PR, unresolved inline review thread (`file:line`), and ANSI-stripped failing CI log aggregation
- `vcs-brief doctor`: local `git`, `gh`, and `gh auth status` check

Default plain-text output stays within `3,600` bytes using section-priority trimming; `--json` outputs a deterministic structured schema. Run `vcs-brief --help` or `vcs-brief <subcommand> --help` for the full Tool Manual.

## Install Pack

```bash
al install https://github.com/apexmind-lab/vcs-brief.git
```

## Install Binary

### From GitHub Releases

Download the release asset matching your platform into `${XDG_BIN_HOME:-$HOME/.local/bin}/vcs-brief` (or `%USERPROFILE%\.local\bin\vcs-brief.exe` on Windows):

- Linux (`x86_64` musl): `vcs-brief-x86_64-unknown-linux-musl`
- macOS (Apple Silicon): `vcs-brief-aarch64-apple-darwin`
- macOS (Intel): `vcs-brief-x86_64-apple-darwin`
- Windows (`x86_64` MSVC): `vcs-brief-x86_64-pc-windows-msvc.exe`

Find the newest platform tag (`linux-*`, `macos-*`, or `windows-*`):

```bash
gh release list --repo apexmind-lab/vcs-brief --limit 20
```

Linux (`x86_64` musl; for macOS replace `linux-` with `macos-` and `ASSET` with `vcs-brief-aarch64-apple-darwin` or `vcs-brief-x86_64-apple-darwin`):

```bash
TAG=$(gh release list --repo apexmind-lab/vcs-brief --limit 20 --json tagName --jq '[.[].tagName | select(startswith("linux-"))][0]')
ASSET='vcs-brief-x86_64-unknown-linux-musl'
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
mkdir -p "$BIN_DIR"
gh release download "$TAG" --repo apexmind-lab/vcs-brief --pattern "$ASSET" --output "$BIN_DIR/vcs-brief" --clobber
chmod +x "$BIN_DIR/vcs-brief"
```

Windows (PowerShell):

```powershell
$Tag = gh release list --repo apexmind-lab/vcs-brief --limit 20 --json tagName --jq '[.[].tagName | select(startswith("windows-"))][0]'
$BinDir = if ($env:XDG_BIN_HOME) { $env:XDG_BIN_HOME } else { Join-Path $env:USERPROFILE '.local\bin' }
New-Item -ItemType Directory -Force $BinDir | Out-Null
gh release download $Tag --repo apexmind-lab/vcs-brief --pattern vcs-brief-x86_64-pc-windows-msvc.exe --output (Join-Path $BinDir 'vcs-brief.exe') --clobber
```

### From Source

```bash
cargo install --path . --root ~/.local
```

If using a custom `XDG_BIN_HOME` outside `~/.local/bin`, copy or build into `${XDG_BIN_HOME}` (e.g., `cargo install --path . --root "${XDG_BIN_HOME%/bin}"` when `XDG_BIN_HOME` ends with `/bin`).

## Verify

```bash
vcs-brief doctor
```
