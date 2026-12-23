# Validation

What is checked, against what, and what is not. All tests run with `cargo test`, and on Windows and macOS (Apple processor) for every change (`.github/workflows/ci.yml`). Files and data in the tests are made up; none are research data.

## Against independent references

| What | Reference | Test |
|---|---|---|
| Pixels of `.czi` files: every packing and layout that is read | [czifile](https://github.com/cgohlke/czifile) 2026.12.12, on made-up files | `tests/czi.rs` |
| Pixels of TIFF, PNG and JPEG files | the values they were written with, by tifffile and Pillow | `tests/pictures.rs` |
| Diffusion into a sphere | the calculated filling of a sphere | `tests/beads.rs` |

By hand, version 1.0.0 was also compared with czifile on 11 public files from Zeiss microscopes. They are not in this repository because of their license.

## Against the program that LifScope replaces

Peaks, areas, smoothing, fits, ratios, unmixing, beads, diffusion fits and replicates give the values of an earlier Python version by the same author, stored in `tests/*.json`. This shows that the rewrite changed nothing. It does not show independently that the methods are right.

## What you rely on without seeing it

`tests/trust.rs` checks that originals are never written over, that a failed export leaves an older file as it was, that gaps and damage do not enter values, that lost series, reduced images and converted numbers are said, and that no length is shown that the file does not state.

## Changed in 1.1.0

Pixels that were never recorded are left out of means and SDs. Values of regions that include gaps between tiles are therefore higher than in 1.0.0. Regions without gaps are not affected. Projections, histograms and the display still show gaps as 0.

## Not validated

- `.lif` pixels have been compared with the earlier Python program and with made-up files, not with LAS X.
- No recorded lambda scan from a Zeiss microscope has been available; the tests use a made-up one.
- Graphics are checked by eye. Different graphics drivers may round colours differently; values do not come from the graphics card.
- Diffusion coefficients assume round beads, free diffusion and a constant concentration outside. The program says when a fit should not be relied on, but cannot check these assumptions.
- LifScope is for research. It is not made for diagnosis.

If you publish numbers, state the version you used and keep the original recordings.
