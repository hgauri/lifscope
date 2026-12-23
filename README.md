# LifScope

**A fast viewer for Leica `.lif` files: lambda scans, channels, z-stacks and time series.**

[![CI](../../actions/workflows/ci.yml/badge.svg)](../../actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

![A lambda scan of beads with two dyes: the scan in its true colours, two regions, and their emission spectra under a strip of band images](docs/images/lambda-scan.png)

LifScope opens confocal files from Leica microscopes without LAS X. Draw a region and read its emission spectrum, intensity over time or depth profile at once, turn a z-stack in 3D, and save figures and numbers. It is one 6 MB Windows program, written in Rust, with nothing to install.

[**Download LifScope.exe**](LifScope.exe?raw=true) · [Quick start](#quick-start) · [What has changed](CHANGELOG.md)

## Features

- **Spectra from lambda scans.** Peak position, width at half height, background subtraction, normalising, smoothing, and fits with up to three Gaussians. Each image in the strip sits right above its point on the curve.
- **Compare.** Put regions or whole series on one graph, or plot the difference or ratio of two curves.
- **Channels.** A histogram and display range for every detector, 19 colour maps, overlay or side by side.
- **Z-stacks in 3D.** Maximum, mean, see-through and surface rendering on the graphics card, with clipping and true proportions.
- **Time series.** Curves on the recorded frame times, exponential fits with half-times, and playback.
- **Export.** PNG with a scale bar, ImageJ TIFF, graphs as PNG or SVG, curves and results as CSV.

**The display never changes the data.** Contrast, colours and zoom change only the display. Curves, tables and TIFF exports always use the counts as recorded, and your `.lif` files are only read, never written.

| Channels | Z-stack in 3D |
|---|---|
| ![Two detectors overlaid, each with its own histogram](docs/images/channels.png) | ![Four coated capsules, see-through, in a box with side lengths](docs/images/volume.png) |

![Dye entering two beads: two regions, their curves and exponential fits](docs/images/time-series.png)

*All pictures show the sample file that comes with the program. Its data is made up.*

## Quick start

1. Download [LifScope.exe](LifScope.exe?raw=true) and double-click it. The program is not signed, so Windows may warn you the first time: choose *More info*, then *Run anyway*.
2. Drop `.lif` files or a folder on the window. No data at hand? Choose *File > Open the sample*.
3. Drag on the image to measure a region.

It needs a graphics driver with OpenGL 3.3.

| To do this | Do that |
|---|---|
| Measure a region | Drag on the image; drag inside it to move it, drag a corner to resize it |
| Mark the background | Shift and drag on the image |
| Go to a wavelength, depth or time | Slider below the image, click on the graph, or arrow keys |
| Combine a range of images | Shift and drag on the graph |
| Zoom, move | Scroll; hold Space and drag |
| Compare series | Ctrl or Shift and click in the explorer |
| Switch the view | 1 one image, 2 gallery, 3 projection, 4 3D |

F1 lists every shortcut.

## Build from source

With [Rust](https://rustup.rs) installed, in a copy of this repository:

    cargo run --release            # or: cargo run --release -- scan.lif folder
    cargo test

It also builds and runs on Linux. macOS has not been tried.

## What it does not do

It reads `.lif` only, not `.lof`, `.xlef` or TIFF. There is no spectral unmixing, phasor plot, particle finding, polygon region, annotation or movie export.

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
| `src/data.rs` | planes, regions, curves, combined images, volumes, background workers |
| `src/math.rs`, `src/profile.rs` | peaks, fits, smoothing; the steps from raw curve to graph |
| `src/gpu.rs`, `src/volume.frag` | textures, image and volume shaders |
| `src/theme.rs` | the design system: colours, type, icons, controls ([DESIGN.md](DESIGN.md)) |
| `src/app.rs`, `src/app/` | the window: `action` (every command, once), `shell` (menus, toolbar, status bar), `files` (explorer), `nav` (view and position), `stage` (images, 3D), `side` (properties), `dock` and `graph` (profile, results, messages), `save` |
| `src/export.rs` | PNG, SVG, ImageJ TIFF |
| `src/demo.rs` | scripted checks: start with `LIFSCOPE_DEMO="until open; tour C:\out; quit"` to save a picture and the curves of every series |

`cargo test` checks the results against stored reference values (`tests/reference.json`).

</details>

## Help and contributing

Found a bug, or a file that does not open? [Open an issue](../../issues) with the version (*Help > About LifScope*) and what you did. Please do not attach unpublished data.

## License and credits

LifScope is free to use, change and share under the [MIT License](LICENSE).

Built with [egui](https://github.com/emilk/egui). Icons: [Lucide](https://lucide.dev), ISC License. Font: IBM Plex Sans, SIL Open Font License, where Segoe UI is not installed. Colour maps: matplotlib. License texts are in [assets](assets).

LifScope is an independent project, not made or endorsed by Leica Microsystems. Leica and LAS X are their trademarks.
