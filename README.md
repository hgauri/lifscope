# LifScope

**A fast viewer for Leica `.lif` files, Zeiss `.czi` files and image stacks: lambda scans, channels, z-stacks and time series.**

[![CI](../../actions/workflows/ci.yml/badge.svg)](../../actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

![A lambda scan of beads with two dyes: the scan in its true colours, two regions, and their emission spectra under a strip of band images](docs/images/lambda-scan.png)

LifScope opens files from Leica and Zeiss microscopes without LAS X or ZEN. Draw a region and read its emission spectrum, intensity over time or depth profile at once, turn a z-stack in 3D, and save figures and numbers. It is one small program for Windows and for Macs with an Apple processor, written in Rust, with nothing to install.

[**Download**](../../releases) · [Quick start](#quick-start) · [What has changed](CHANGELOG.md)

## Features

- **Spectra from lambda scans.** Peak position, width at half height, background subtraction, normalising, smoothing, and fits with up to three Gaussians. Each image in the strip sits right above its point on the curve.
- **Compare.** Put regions or whole series on one graph, or plot the difference or ratio of two curves.
- **Channels.** A histogram and display range for every detector, 19 colour maps, overlay or side by side.
- **Z-stacks in 3D.** Maximum, mean, see-through and surface rendering on the graphics card, with clipping, and in true proportions where the file states the pixel size and the plane spacing.
- **Time series.** Curves on the recorded frame times, exponential fits with half-times, and playback.
- **Unmixing.** Separate overlapping dyes with reference spectra from regions, CSV files or the scan itself, and see how well they explain every pixel.
- **Beads.** Find and follow round beads, droplets or cells, and measure intensity, radial profiles and diffusion coefficients.
- **Replicates.** Compare many images by one number each, grouped with SD or SEM, side by side or along an axis such as ionic radius.
- **Zeiss `.czi` files.** Z-stacks, time series, channels, spectral scans, tile scans, well plates (one series per position) and colour images, uncompressed or packed with Zstd, JPEG XR, JPEG or LZW.
- **Images too.** TIFF, TIFF stacks, PNG and JPEG open next to them.
- **Export.** One series or all of them: PNG with a scale bar, ImageJ TIFF, movies (MP4, AVI, GIF), graphs as PNG or SVG, curves and results as CSV.

**The display never changes the data.** Contrast, colours and zoom change only the display. Curves and tables use the counts as recorded, and TIFF exports store them. The exceptions, 32-bit integers and 64-bit floating point numbers, are read as 32-bit floating point, and the metadata say so. Your files are only read, and LifScope refuses to save over a file that is open. [VALIDATION.md](VALIDATION.md) says what is tested, against what, and what is not.

| Channels | Z-stack in 3D |
|---|---|
| ![Two detectors overlaid, each with its own histogram](docs/images/channels.png) | ![Four coated capsules, see-through, in a box with side lengths](docs/images/volume.png) |

![Dye entering two beads: two regions, their curves and exponential fits](docs/images/time-series.png)

| Unmixing | Beads |
|---|---|
| ![Two dyes separated in a lambda scan, with their reference spectra](docs/images/unmixing.png) | ![Numbered beads filling with dye, their diffusion coefficients and the fit for one of them](docs/images/beads.png) |

*All pictures show the sample file that comes with the program. Its data is made up.*

## Quick start

1. Download the ZIP file for your system from [Releases](../../releases) and [check it](#before-the-first-start): `windows-x64`, or `macos-arm64` for Macs with an M1 or later. Extract it and start `LifScope.exe`, or move `LifScope` to your Applications folder.
2. Drop `.lif` or `.czi` files, images or a folder on the window. No data at hand? Choose *File > Open the sample*.
3. Drag on the image to measure a region.

It needs 64-bit Windows 10 or later with a graphics driver for OpenGL 3.3, or macOS 11 or later on an Apple processor. Macs with an Intel processor are not supported. Movies as MP4 also need [ffmpeg](https://ffmpeg.org), which is not part of LifScope: the export window shows which copy it found, and lets you choose another. AVI and GIF movies do not need it.

### Before the first start

The program is not signed by a registered developer, so neither Windows nor macOS can tell who made it. Get it only from the Releases page of this repository, and compare its SHA-256 with the one published there. If the two differ, delete the file.

    Get-FileHash LifScope-1.2.0-windows-x64.zip            # Windows, in PowerShell
    shasum -a 256 LifScope-1.2.0-macos-arm64.zip           # macOS, in Terminal

Windows may warn you. macOS refuses to open a downloaded copy that Apple has not checked; Apple explains [what that means and how to allow a single app that you trust](https://support.apple.com/guide/mac-help/mh40616/mac). If your computer is managed by your institute, ask its IT department first. You can also [build it yourself](#build-from-source).

**Copy recordings to a local disk before you open them.** The file is read while you work, so a network drive or USB stick that disconnects can end the program. Your recording is not changed by that.

| To do this | Do that |
|---|---|
| Measure a region | Drag on the image; drag inside it to move it, drag a corner to resize it |
| Mark the background | Shift and drag on the image |
| Go to a wavelength, depth or time | Slider below the image, click on the graph, or arrow keys |
| Combine a range of images | Shift and drag on the graph |
| Zoom, move | Scroll; hold Space and drag |
| Compare series | Ctrl (on a Mac Cmd) and click in the explorer, or Shift and click for all in between |
| Export many series | *File > Export several series* |
| Switch the view | 1 one image, 2 gallery, 3 projection, 4 3D |

F1 lists every shortcut.

## How numbers are made

- Mean and SD are taken over the pixels of a region. The SD is that of the pixels themselves (divided by n, not n − 1).
- Pixels that were never recorded, such as gaps between tiles, do not count. If a region holds none that were recorded, or part of it is damaged in the file, the value stays empty and a note says why.
- Lengths appear only where the file states them. A stack without a plane spacing is marked "Not to scale".
- In CSV files, text that a spreadsheet would run as a formula has an apostrophe in front. Numbers are never touched.

## What LifScope keeps on your computer

LifScope does not use the network and sends nothing. In `%APPDATA%\LifScope`, on a Mac in `~/Library/Application Support/LifScope`, it keeps your settings, the paths of recent files, and the regions, background and display ranges you set in each file. *File > Clear history* removes the paths and regions; without *File > Remember files and regions* they are not kept at all.

## Build from source

With [Rust](https://rustup.rs) installed, in a copy of this repository:

    cargo run --release            # or: cargo run --release -- scan.lif folder
    cargo test

The program is then in `target/release`. It also builds and runs on Linux.

Scripted checks of the window (`LIFSCOPE_DEMO`, `src/demo.rs`) are in debug builds and in those made with `--features script`, not in released programs. `lifscope --check` measures the built-in sample without opening a window and ends with code 0 if the result is right.

## What it does not do

On a Mac, files open from inside LifScope or by dropping them on its window, not by a double-click in Finder. It does not read `.lof` or `.xlef`, nor `.czi` recordings split over several files. A `.czi` image of more than 400 megapixels opens from a reduced copy in the file, and its metadata say so. Files on a network drive or USB stick should be copied first (see above). Beads have to be round; there are no polygon regions, phasor plots or annotations.

## Why it is fast

- The file is mapped, not read. Opening it costs only its header, and memory goes to what is on screen.
- Pixels go to the graphics card as recorded. Range and colours are applied there, so moving a slider never touches them again.
- Small copies of all images show at once; full resolution follows for the image in view and its neighbours.
- Curves are made on background threads that drop work nobody is waiting for, and nothing is drawn while nothing changes.

<details>
<summary>Where things are in the code</summary>

| File | Does |
|---|---|
| `src/lif.rs` | `.lif` header and pixel layout, mosaics |
| `src/czi.rs` | `.czi` directory, metadata, and planes put together from their blocks |
| `src/tiff.rs`, `src/pictures.rs` | TIFF, PNG and JPEG |
| `src/data.rs` | planes, regions, curves, combined images, volumes, background workers |
| `src/math.rs`, `src/profile.rs` | peaks, fits, smoothing; the steps from raw curve to graph |
| `src/beads.rs`, `src/diffusion.rs` | finding, following and measuring beads; diffusion into a sphere |
| `src/unmix.rs` | unmixing, and spectra found in a scan |
| `src/compare.rs` | replicates and their chart |
| `src/cover.rs` | which pixels were recorded, never recorded, or are damaged |
| `src/keep.rs` | saving files whole or not at all, and never over an open recording |
| `src/gpu.rs`, `src/volume.frag` | textures, image and volume shaders |
| `src/theme.rs` | the design system: colours, type, icons, controls ([DESIGN.md](DESIGN.md)) |
| `src/app.rs`, `src/app/` | the window: `action` (every command, once), `shell` (menus, toolbar, status bar), `files` (explorer), `nav` (view and position), `stage` (images, 3D), `side` (properties), `dock` and `graph` (profile, results, messages), `beads`, `unmixing`, `comparing`, `save`, `batch` (many series, movies) |
| `src/export.rs`, `src/movie.rs` | PNG, SVG, ImageJ TIFF; MP4, AVI, GIF |
| `src/demo.rs` | scripted checks: start a build that has them with `LIFSCOPE_DEMO="until open; tour C:\out; quit"` to save a picture and the curves of every series |
| `tools/` | `notices.py` writes `THIRD_PARTY_NOTICES.txt`, `pack.py` the ZIP file of a release |

`cargo test` checks the results against stored reference values (`tests/*.json`).

</details>

## Help and contributing

Found a bug, or a file that does not open? [Open an issue](../../issues) with the version (*Help > About LifScope*) and what you did. Please do not attach unpublished data. For security problems see [SECURITY.md](SECURITY.md). To cite LifScope, use [CITATION.cff](CITATION.cff).

## License and credits

LifScope is free to use, change and share under the [MIT License](LICENSE).

Built with [egui](https://github.com/emilk/egui). Icons: [Lucide](https://lucide.dev), ISC License. Font: IBM Plex Sans, SIL Open Font License, where Segoe UI is not installed. Colour maps: matplotlib. The `.czi` reader follows [czifile](https://github.com/cgohlke/czifile) by Christoph Gohlke, and its results are tested against it; JPEG XR images are read with [openreadout-jpegxr](https://crates.io/crates/openreadout-jpegxr), a port of Microsoft's jxrlib. [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt) names every part made by others, with its license; the program shows it under *Help > Licenses*.

LifScope is an independent project, not made or endorsed by Leica Microsystems or Carl Zeiss. Leica and LAS X, and ZEISS and ZEN, are their trademarks.
