# LifScope

**A fast viewer for Leica `.lif` files, Zeiss `.czi` files and image stacks: lambda scans, channels, z-stacks and time series.**

[![CI](../../actions/workflows/ci.yml/badge.svg)](../../actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

![A lambda scan of beads with two dyes: the scan in its true colours, two regions, and their emission spectra under a strip of band images](docs/images/lambda-scan.png)

LifScope opens files from Leica and Zeiss microscopes without LAS X or ZEN. Draw a region and read its emission spectrum, intensity over time or depth profile at once, turn a z-stack in 3D, and save figures and numbers. It is one 9 MB Windows program, written in Rust, with nothing to install.

[**Download LifScope.exe**](LifScope.exe?raw=true) · [Quick start](#quick-start) · [What has changed](CHANGELOG.md)

## Features

- **Spectra from lambda scans.** Peak position, width at half height, background subtraction, normalising, smoothing, and fits with up to three Gaussians. Each image in the strip sits right above its point on the curve.
- **Compare.** Put regions or whole series on one graph, or plot the difference or ratio of two curves.
- **Channels.** A histogram and display range for every detector, 19 colour maps, overlay or side by side.
- **Z-stacks in 3D.** Maximum, mean, see-through and surface rendering on the graphics card, with clipping and true proportions.
- **Time series.** Curves on the recorded frame times, exponential fits with half-times, and playback.
- **Unmixing.** Separate overlapping dyes with reference spectra from regions, CSV files or the scan itself, and see how well they explain every pixel.
- **Beads.** Find and follow round beads, droplets or cells, and measure intensity, radial profiles and diffusion coefficients.
- **Replicates.** Compare many images by one number each, grouped with SD or SEM, side by side or along an axis such as ionic radius.
- **Zeiss `.czi` files.** Z-stacks, time series, channels, spectral scans, tile scans, well plates (one series per position) and colour images, uncompressed or packed with Zstd, JPEG XR, JPEG or LZW.
- **Images too.** TIFF, TIFF stacks, PNG and JPEG open next to them.
- **Export.** One series or all of them: PNG with a scale bar, ImageJ TIFF, movies (MP4, AVI, GIF), graphs as PNG or SVG, curves and results as CSV.

**The display never changes the data.** Contrast, colours and zoom change only the display. Curves, tables and TIFF exports always use the counts as recorded, and your files are only read, never written.

| Channels | Z-stack in 3D |
|---|---|
| ![Two detectors overlaid, each with its own histogram](docs/images/channels.png) | ![Four coated capsules, see-through, in a box with side lengths](docs/images/volume.png) |

![Dye entering two beads: two regions, their curves and exponential fits](docs/images/time-series.png)

| Unmixing | Beads |
|---|---|
| ![Two dyes separated in a lambda scan, with their reference spectra](docs/images/unmixing.png) | ![Numbered beads filling with dye, their diffusion coefficients and the fit for one of them](docs/images/beads.png) |

*All pictures show the sample file that comes with the program. Its data is made up.*

## Quick start

1. Download [LifScope.exe](LifScope.exe?raw=true) and double-click it. The program is not signed, so Windows may warn you the first time: choose *More info*, then *Run anyway*.
2. Drop `.lif` or `.czi` files, images or a folder on the window. No data at hand? Choose *File > Open the sample*.
3. Drag on the image to measure a region.

It needs a graphics driver with OpenGL 3.3. Movies as MP4 also need [ffmpeg](https://ffmpeg.org); AVI and GIF do not.

| To do this | Do that |
|---|---|
| Measure a region | Drag on the image; drag inside it to move it, drag a corner to resize it |
| Mark the background | Shift and drag on the image |
| Go to a wavelength, depth or time | Slider below the image, click on the graph, or arrow keys |
| Combine a range of images | Shift and drag on the graph |
| Zoom, move | Scroll; hold Space and drag |
| Compare series | Ctrl and click in the explorer, or Shift and click for all in between |
| Export many series | *File > Export several series* |
| Switch the view | 1 one image, 2 gallery, 3 projection, 4 3D |

F1 lists every shortcut.

## Build from source

With [Rust](https://rustup.rs) installed, in a copy of this repository:

    cargo run --release            # or: cargo run --release -- scan.lif folder
    cargo test

It also builds and runs on Linux. macOS has not been tried.

## What it does not do

It does not read `.lof` or `.xlef`, nor `.czi` recordings split over several files. A `.czi` image of more than 400 megapixels opens from a reduced copy in the file, and its metadata say so. Beads have to be round; there are no polygon regions, phasor plots or annotations.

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
| `src/gpu.rs`, `src/volume.frag` | textures, image and volume shaders |
| `src/theme.rs` | the design system: colours, type, icons, controls ([DESIGN.md](DESIGN.md)) |
| `src/app.rs`, `src/app/` | the window: `action` (every command, once), `shell` (menus, toolbar, status bar), `files` (explorer), `nav` (view and position), `stage` (images, 3D), `side` (properties), `dock` and `graph` (profile, results, messages), `beads`, `unmixing`, `comparing`, `save`, `batch` (many series, movies) |
| `src/export.rs`, `src/movie.rs` | PNG, SVG, ImageJ TIFF; MP4, AVI, GIF |
| `src/demo.rs` | scripted checks: start with `LIFSCOPE_DEMO="until open; tour C:\out; quit"` to save a picture and the curves of every series |

`cargo test` checks the results against stored reference values (`tests/*.json`).

</details>

## Help and contributing

Found a bug, or a file that does not open? [Open an issue](../../issues) with the version (*Help > About LifScope*) and what you did. Please do not attach unpublished data.

## License and credits

LifScope is free to use, change and share under the [MIT License](LICENSE).

Built with [egui](https://github.com/emilk/egui). Icons: [Lucide](https://lucide.dev), ISC License. Font: IBM Plex Sans, SIL Open Font License, where Segoe UI is not installed. Colour maps: matplotlib. The `.czi` reader follows [czifile](https://github.com/cgohlke/czifile) by Christoph Gohlke, and its results are tested against it; JPEG XR images are read with [openreadout-jpegxr](https://crates.io/crates/openreadout-jpegxr), a port of Microsoft's jxrlib. License texts are in [assets](assets).

LifScope is an independent project, not made or endorsed by Leica Microsystems or Carl Zeiss. Leica and LAS X, and ZEISS and ZEN, are their trademarks.
