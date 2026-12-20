# Bundled spelling dictionary (en_US)

`cb-spell` embeds these files with `include_str!` (`Speller::load_bundled`); nothing here is read at run time.

| File | What it is |
|---|---|
| `en_US.aff` | Hunspell affix file (UTF-8) |
| `en_US.dic` | Hunspell word list (UTF-8, LF line endings, 49,568 stems) |
| `philosophy.dic` | Words of philosophy en_US lacks, written for this app (nothing upstream), read together with `en_US.dic` |
| `LICENSE` | The upstream copyright and license notice, copied verbatim |

## Source

The other files are the `dictionary-en` package (version 4.0.0) of the `wooorm/dictionaries` repository, copied unmodified
(only renamed from `index.aff` / `index.dic` / `license`):

- Repository: <https://github.com/wooorm/dictionaries/tree/main/dictionaries/en>
- Pinned commit: `836d7c2032167880e639a1fe522748733e528c2d` (the latest commit touching `dictionaries/en` when copied,
  2026-12-16)
- Exact files:
  - <https://raw.githubusercontent.com/wooorm/dictionaries/836d7c2032167880e639a1fe522748733e528c2d/dictionaries/en/index.aff>
  - <https://raw.githubusercontent.com/wooorm/dictionaries/836d7c2032167880e639a1fe522748733e528c2d/dictionaries/en/index.dic>
  - <https://raw.githubusercontent.com/wooorm/dictionaries/836d7c2032167880e639a1fe522748733e528c2d/dictionaries/en/license>

`wooorm/dictionaries` generates that package from the SCOWL "en_US Hunspell Dictionary, Version 2020.12.07"
(SCOWL size 60, American spelling) by Kevin Atkinson, <http://wordlist.aspell.net/dicts/>.

Checksums of the copied files:

| File | SHA-256 | Git blob SHA-1 (upstream) |
|---|---|---|
| `en_US.aff` | `8ae1f19d4840d957728ad90555d5a8dff6cc5c046279c95ff0c00fc0a0136c7b` | `9e7cb1e2f1c2cc3faff5a7ae2d5c041091017bdb` |
| `en_US.dic` | `f0b1a234bd178bdd01875b2a392a9647f888b8fe879f79c52aae62c2759b3647` | `b41fd203e6daf76934db99dec6572a230516368a` |
| `LICENSE` | `2a7e8d8ae9e8facc84818546ae2a8d83aec5e9c80a675ff789acd1c338b53b3d` | `6b5b49088c4ae6f871bdb1c741b15fd837868572` |

Verified 2026-12-16: `git hash-object` of each local file equals the blob SHA-1 that the GitHub contents API reports for
`dictionaries/en/{index.aff,index.dic,license}` at the pinned commit, and the package's `package.json` at that commit
declares `"license": "(MIT AND BSD)"`.

## License

Permissive. The package declares its license as `(MIT AND BSD)`; the governing text is the SCOWL notice in `LICENSE`:

- the word list is "Copyright 2000-2018 by Kevin Atkinson", with permission "to use, copy, modify, distribute and sell
  these word lists ... for any purpose ... without fee, provided that the above copyright notice appears in all copies
  and that both that copyright notice and this permission notice appear in supporting documentation";
- the affix file derives from Geoff Kuenning's Ispell `english.aff` (BSD license);
- the remaining sources (Moby Words II, 12Dicts, ENABLE, Brian Kelk's word list, census names) are public domain or
  under the permissive notices reproduced in `LICENSE` (WordNet 1.6, UKACD).

Obligation for distribution: keep `LICENSE` (the copyright and permission notices) with the source and include it in the
documentation or about box of any binary that embeds the dictionary.

## Updating

Replace the three files with a newer `dictionary-en` (or a SCOWL en_US Hunspell build), update this README's commit,
URLs and checksums, and run `cargo test -p cb-spell` (the bundled-dictionary tests check known words and misspellings).
Keep the files byte-for-byte as published: `.gitattributes` here disables line-ending conversion.
