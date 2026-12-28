# Packaging Fakt-utils

Use Node.js 20+ with Cargo and rustc on PATH. No npm dependencies. Run from the repository root on the target OS. Both builders consume an existing native release build, take the product version from `fakt-core`, and write under `packaging/out/`. Build the app with its default features, without `drive`.

```sh
cargo build --release --locked -p fakt-slint
```

## Windows x64

```powershell
node packaging/build-windows.mjs
```

This needs [NSIS](https://nsis.sourceforge.io) 3. It takes `makensis` from `MAKENSIS`, `PATH`, `Program Files (x86)\NSIS` or `%LOCALAPPDATA%\tauri\NSIS`, whichever is there first, and produces `Rust-fakt-utils-R<version>-windows-x64-setup.exe`. It never launches setup. To check a build from another worktree, pass its root, e.g. `node packaging/build-windows.mjs C:\AI\fakt-utils-rust`. The script reads both the payload and Cargo metadata there. The program must not need the Visual C++ runtime, which setup does not bring: `.cargo/config.toml` links it in, and the script refuses one that does. A console executable, including a `drive` build, produces a non-installable `CHECK-ONLY.exe` which aborts at startup.

- `fakt-utils.com` is the build's `fakt-utils-console.exe`: it runs [commands](../docs/CLI.md) from a shell, which does not wait for a program with a window. Setup also has it add the app's folder to the user's `Path`, and the uninstaller has it taken out: NSIS cuts texts after 1024 characters. The choice is kept as `Command` in the uninstall entry.
- Up to R2.5.1-Alpha2 the program was `fakt-utils-editor.exe`. Setup replaces it, and the shortcuts and the taskbar button that lead to it.
- The installer uses the current user's `%LOCALAPPDATA%\Fakt-utils`, HKCU and Start menu. The desktop shortcut starts unchecked and follows the existing shortcut on upgrade. Close the app first. Reinstalling replaces the files in place, with no version comparison.
- The former Tauri version's default installation shares this folder and HKCU uninstall entry. Setup verifies the publisher, executable, uninstall command and stored location, replaces the uninstaller and shortcuts, and removes the old `fakt-utils-desktop.exe` and Tauri installation values. It leaves user settings and WebView2 alone. A custom Tauri location stops setup. Remove a custom Tauri installation separately before switching.
- Java v2.4.9 uses Inno Setup, a separate app ID, Program Files and all-users shortcuts. It stays installed. A shortcut never stops setup: one named `Fakt-utils` that leads to another program is left alone, and this app's is then `Fakt-utils (Rust)`; one that leads nowhere may be replaced (OneDrive brings those of another computer's desktop). Setup ignores `/D=`, checks for Java files (its program has the same name, so by the `javafx` folder and Inno's data files) and never runs another uninstaller. Neither package registers file associations.
- To try setup without touching the installed app, define `DIR`, `ARP`, `MENUS`, `DESKS`, `PINS` and `ENVKEY` in a copy of `installer.nsi`.
- Edit `files` in `build-windows.mjs` to add a sidecar such as a PDF DLL. This list generates both install and removal commands. Keep obsolete filenames in `retired` and include any additional third-party terms. Uninstall removes matching shortcuts and known files, then removes the folder only if empty.

## Linux

```sh
node packaging/build-linux.mjs
```

Use a GNU/Linux amd64 or arm64 build with `dpkg-deb` and GNU tar. The optional argument is the source worktree root. The script packages the same tree twice, with a desktop entry and hicolor icons. The Debian package and the program are called `fakt-utils`. It replaces the package `fakt-utils-editor` of releases up to R2.5.1-Alpha2. It installs into `/usr` and sorts prereleases such as `2.4.9~RC1` before stable versions. For the tarball, unpack and run `bin/fakt-utils` inside the extracted folder. For desktop integration, put the extracted `bin` and `share` under a prefix on the desktop's search paths.

Check the output on Linux with `dpkg-deb --info`, `dpkg-deb --contents` and `tar -tzf` on the respective files. Verify the declared runtime libraries on the oldest supported distribution. The dependency list is maintained by hand, except for the lowest glibc version, which is read from the executable: build on the oldest distribution to support. The release workflow uses Ubuntu 22.04.

## macOS (Apple Silicon)

```sh
MACOSX_DEPLOYMENT_TARGET=12.0 cargo build --release --locked -p fakt-slint
node packaging/build-macos.mjs
```

This makes a disk image with `Fakt-utils.app`, which holds the notices in `Contents/Resources`. The app is signed ad hoc only: without an Apple developer account and notarization, macOS blocks its first start until the user allows it under System Settings > Privacy & Security.

## Releases

`.github/workflows/release.yml` builds the installers for the three systems, installs and starts each, and attests them. Push a tag `R<version>` that matches the version of `fakt-core`, then check and publish the draft it makes. Afterwards put the new links into the [README](../README.md#download). Run by hand (`gh workflow run release.yml`), it builds a branch as a trial, with the tests on macOS and Linux, and drafts nothing.

GitHub is sometimes short of Macs and cancels that job after 15 minutes: run the failed jobs again.

## APT repository

`.github/workflows/apt.yml` runs when a release is published or withdrawn, or by hand (`gh workflow run apt.yml`). It takes the Debian packages of the three newest releases (not those still called `fakt-utils-editor`), checks that `release.yml` built them, makes the repository with `build-apt.mjs`, installs from it with apt on Debian and Ubuntu, and puts it on GitHub Pages as <https://apt.fakt-utils.com>. Without the secret `APT_SIGNING_KEY` it publishes nothing and is a trial.

To try it with a package that is not released, give it a trial run of `release.yml` of the last three days, which also publishes nothing: `gh workflow run apt.yml -f trial=<run id>`.

The suite is `preview`. Users have that word and the public key in `/etc/apt/sources.list.d/fakt-utils.sources`: keep the suite, the address and the key, or everyone has to fetch that file again. A stable version gets a second suite.

To set it up once, in Git Bash or a Linux shell, with `apt.yml` already on the default branch:

```sh
repo=Duclevn/fakt-utils-rust
# GitHub Pages, published by the workflow from the default branch and from release tags only
gh api -X POST repos/$repo/pages -f build_type=workflow
gh api -X PUT repos/$repo/environments/github-pages --input - <<< '{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}'
gh api -X POST repos/$repo/environments/github-pages/deployment-branch-policies -f name=scaffold/workspace -f type=branch
gh api -X POST repos/$repo/environments/github-pages/deployment-branch-policies -f name='R*' -f type=tag
# The signing key, made in a GnuPG home of its own. It has no passphrase: whoever has the file can sign.
export GNUPGHOME=$(mktemp -d)
gpg --batch --passphrase '' --quick-generate-key 'Fakt-utils package archive' ed25519 sign never
gpg --armor --export-secret-keys > ~/fakt-utils-apt-key.asc
gh secret set APT_SIGNING_KEY --repo $repo --env github-pages < ~/fakt-utils-apt-key.asc
```

Move `fakt-utils-apt-key.asc` to a password manager or an offline disk: GitHub never shows a secret again. Then tell GitHub the address, before the DNS record exists, so that nobody else can take it:

```sh
gh api -X PUT repos/$repo/pages -f cname=apt.fakt-utils.com
```

Add the DNS record `apt` as a CNAME to `duclevn.github.io`, in Cloudflare as **DNS only** so that GitHub can get the certificate. Then publish:

```sh
gh workflow run apt.yml --repo $repo
# Once GitHub has the certificate, which can take up to a day
gh api -X PUT repos/$repo/pages -F https_enforced=true
```

## Notices and assets

Both builders generate `THIRD-PARTY-NOTICES.txt` and `verapdf-source.tar.gz`: the port of veraPDF is under the Mozilla Public License 2.0, which wants its source to reach whoever gets the program. To run just that step for the host or a specific target, use

```sh
node packaging/notices.mjs
node packaging/notices.mjs x86_64-unknown-linux-gnu
```

Cargo's cache must already cover the locked workspace for the selected target: run `cargo fetch --locked` once. The script combines offline Cargo metadata with the normal dependency tree of `fakt-slint` to avoid workspace feature unification and exclude build tools, procedural macros and tests. It includes licence texts from cached packages, the Slint royalty-free terms, Cascadia Mono, Source Sans Pro and the upstream port inventory. Keep the Slint attribution in Help > About. Review new dependencies and embedded assets before release.

The icon, Apache licence and attribution are from the Java v2.4.9 release. The PNGs are the same picture. `tools/app-icon/make.py` draws the `.ico` and the Mac's `.icns`, each size for itself so that it is sharp. Taffy's published crate omits [its MIT licence](https://github.com/DioxusLabs/taffy/blob/0064bd54cbe38bf1d8bcd6ec6ab0704d45fb048a/LICENSE), so a versioned copy is included here. So it is with the crates of [objc2](https://github.com/madsmtm/objc2).
