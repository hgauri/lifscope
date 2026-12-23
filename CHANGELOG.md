# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [1.2.0] - 2026-12-23
### Added
- **A version for Macs with an Apple processor** (M1 or later, macOS 11 or later), as `LifScope.app` in a ZIP file of its own. It does the same as the one for Windows. Shortcuts use Cmd instead of Ctrl, and full screen is Ctrl+Cmd+F.
- On a Mac, ffmpeg is also found where Homebrew and MacPorts put it.
### Changed
- An open recording is recognised under any other name it has on the disk, also on disks that do not tell upper from lower case.

## [1.1.0] - 2026-12-23
What an audit of 1.0.0 found. **Some numbers change:** means of regions that hold gaps between tiles, see below.
### Changed
- **Pixels that were never recorded no longer count** in means, SDs, profiles, unmixing and bead measurements. Before, gaps between the tiles of a scan counted as zeros and pulled values down. Regions without gaps give the same values as before.
- **Damaged parts of a file leave values empty**, with a note in the graph and in CSV files, where they were measured as black before. The status bar says when an image is partly damaged.
- **3D views and axes show lengths only where the file states them.** Without a plane spacing the view says "Not to scale", where it showed µm before.
- MP4 movies use the ffmpeg found in the PATH or the one you choose, never one that lies beside the program. The export window shows which.
- In CSV files, text that a spreadsheet would run as a formula has an apostrophe in front. Numbers are untouched.
- The scripted checks (`LIFSCOPE_DEMO`) are no longer in released programs.
- The program is no longer in the repository. Its ZIP file comes with each release, with a SHA-256 to compare.
### Added
- **LifScope refuses to save over a recording that is open**, whatever the format, and suggests another name. Files are written whole or not at all: an export that fails leaves an older file as it was.
- **Series that a cut-off file has lost are named**, instead of missing without a word.
- **What was reduced or converted is said everywhere it matters**: in the status bar, the metadata and the exported files, for images shown from a reduced copy and for 32-bit integers and 64-bit floating point numbers.
- *File > Clear history*, and *Remember files and regions* to keep nothing.
- *Help > Licenses*, and `THIRD_PARTY_NOTICES.txt` with every part made by others.
- An icon and version details for Windows; `--check` tests the program without a window.
- [VALIDATION.md](VALIDATION.md), [SECURITY.md](SECURITY.md) and [CITATION.cff](CITATION.cff).
### Fixed
- One missing or damaged image no longer spoils the rest of a curve or its fit.
- Errors at the end of a GIF movie are reported.
- Letters missing from the font of saved figures, such as in Greek or accented names.
- The sample is removed from the temporary folder on exit.

## [1.0.0] - 2026-12-23
### Added
- **Opens Zeiss `.czi` files**: z-stacks, time series, channels, tile scans, colour images and well plates, with one series for every position, named after its well. Pixel size, plane spacing, frame times, channel names and colours, dyes, lasers and exposures come from the file, and nothing is made up where it says nothing.
- Spectral scans from Zeiss detectors open as lambda scans, with everything that works on them. Other channels recorded with them become a series of their own.
- Reads uncompressed blocks and those packed with Zstd, JPEG XR, JPEG or LZW, in 8 or 16 bits, 32-bit integers and floating point. Blocks are unpacked when they are looked at, so large files open at once.
- An image of more than 400 megapixels opens from a reduced copy in the file, and its metadata say so.
- A file that is damaged, or packed in a way that cannot be read, gives a message instead of a black image.
### Changed
- The slider for time points of z-stacks and lambda scans shows the time, where the file records it.
- An export that fails names each reason once instead of once per series, and makes the folder if it is missing.
- The colours of TIFF channels can be orange, where it was yellow or red before.

## [0.62.0] - 2026-12-23
### Added
- **Opens TIFF, TIFF stacks (also from ImageJ, and OME-TIFF), PNG and JPEG**, with the pixel size, spacing, times and channels the file states. Nothing is made up: without a pixel size there is no scale bar.
- **Beads**: finds round beads, droplets or cells, says when their outlines are unclear, follows them through time, and measures intensity, radial profiles and how fast dye diffuses in (three estimates, with R² and whether to rely on them).
- **Unmixing** of lambda scans: references from regions, pixels, CSV files or other series, or found in the scan itself; maps of the amounts, residual, best match and the fit at a pixel; maps saved as a 32-bit TIFF.
- **Compare**: series or regions as bars or points, replicates grouped with SD or SEM, placed by ionic radius or any other value, with a control drawn as a line.
- **Export several series** at once: TIFF stacks, pictures, curves, graphs, movies and one results table. Files that exist are never replaced.
- **Movies** through time, depth or wavelength as MP4 (with ffmpeg installed), AVI or GIF, with scale bar, time and channel names.
- **Regions, background and display ranges come back** when a file is opened again. They are kept with the program's settings, not in the file.
- Shift and click in the explorer selects everything of the same kind in between.
- A fifth series in the sample: dye diffusing into beads.

## [0.61.0] - 2026-12-22
### Changed
- **The program is now called LifScope** (it was Lambda Scan Viewer): `LifScope.exe`, window title, sample file and scripted checks (`LIFSCOPE_DEMO`). Settings and the window layout carry over at the first start.
- **Each kind of series has its own mark**, different in shape and colour: a spectrum in the scanned colours, stacked sheets for a z-stack, a clock for a time series and a picture for a single image. They stand in the explorer, in its filter and beside the name of the open series.
- New README with pictures of the built-in sample.
### Added
- MIT License.

## [0.60.0] - 2026-12-22
### Changed
- **A new interface.** Menu bar, icon toolbar, explorer with metadata, properties in sections that fold away, a dock below the image and a status bar. Docks can be resized and closed, and the window opens as it was left. The rules behind it are in [DESIGN.md](DESIGN.md).
- **Position below the image**: first, previous, play, next, last, slider, number, wavelength, depth or time, speed and repeat; a second row for time points. A projection has two handles there.
- **Values under the pointer are in the status bar**, for the image (px, µm and the count of every channel) and for the graph, where the box that covered the curves is gone.
- **The legend no longer drops curves**: it has units, takes two lines when it needs them and names the rest on hover. Fits have a shade of their curve's colour, and spreads (±SD) no longer hide the curves.
- Region colours in the list and on the image always agree.
- Text is in Segoe UI on Windows.
### Added
- **A histogram for every channel**, from all recorded pixels of the image shown, with handles for the display range, Min and Max to type, Auto and full range. It says how many pixels are at the detector's maximum and how many are brighter than the display range.
- **Show one channel alone**, and go back to the ones that were on.
- **Results as a table** that sorts, with units; it is the exported table.
- **Undo and redo** for regions, right-click menus on the image and the graph, actual size (one image pixel to one screen pixel), full screen, copying the metadata, a list of messages and one of all shortcuts (F1).
- **3D**: axes that show the orientation, and settings grouped into rendering, camera, clipping and overlays.

## [0.59.1] - 2026-12-22
### Fixed
- **Time series use the recorded frame times** when the file stores one per channel. Before, frames were spaced evenly, which was up to 1.1 s off at the end of a series.
- **Transmitted light starts switched off** in time series too, so it no longer washes out the fluorescence.
- **Dye-separated images** name their channels Dye 1, Dye 2 instead of the detectors.
- **Scans with one or a few bands** show their point on the graph and whole pictures above it.
### Changed
- Less memory: up to 128 MB of full-size images are kept ready instead of 256 MB.

## [0.59.0] - 2026-12-22
### Added
- **First version in Rust**, as one program file. It opens `.lif` files, shows lambda scans, z-stacks and time series in one window, measures regions, fits peaks and exponentials, compares series, turns z-stacks in 3D and saves PNG, SVG, CSV and ImageJ TIFF.
- **Scripted checks**: the program can go through every series of the opened files and save its picture and curves.

Earlier versions were a separate Python program and are not part of this repository.
