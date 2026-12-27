# Third-party notices

## Moviebox-Desktop

Portions of the MovieBox provider source-resolution and download-link recovery implementation in the following files are adapted from [MrGodFavourite/Moviebox-Desktop](https://github.com/MrGodFavourite/Moviebox-Desktop):

- `src/providers/moviebox/website.rs`
- `src/providers/moviebox/legacy.rs`
- `src/providers/moviebox/ugc.rs`

Copyright (c) 2026 mesamirh (original MovieBox-Tui)  
Copyright (c) 2026 solo12345689 (AnyFilm)  
Copyright (c) 2026 MrGodFavourite (MovieBox TV modifications)

These portions are distributed under the MIT License. The full license text is preserved in [licenses/Moviebox-Desktop-MIT.txt](licenses/Moviebox-Desktop-MIT.txt).

The surrounding MovieBox-NIXLEK application, TUI, and other project code retain their existing licensing terms.

## MovieBox-Tui download engine

The download engine in `src/download.rs` retains NIXLEK-specific safeguards and incorporates selected locking, resume-validation, and atomic metadata-write improvements adapted from [mesamirh/MovieBox-Tui](https://github.com/mesamirh/MovieBox-Tui), under its MIT License.

Copyright (c) 2026 MovieBox Contributors

The full MIT license text is available in the upstream [LICENSE-MIT](https://github.com/mesamirh/MovieBox-Tui/blob/main/LICENSE-MIT).
