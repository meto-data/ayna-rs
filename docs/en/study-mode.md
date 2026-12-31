# Study Mode & IR Remote

[Türkçe](../tr/calisma-modu.md)

`/study` turns the smart mirror into a calm, borderless, TV-oriented study and settings console driven by an RC-5 infrared remote (or keyboard / mouse). It works **completely offline** on the Raspberry Pi once the study bundle is exported into `data/study/`.

## Key Capabilities

- **Three-tile Hub:** `Modüller` (Quiz Modules), `Ders Notları` (Course Notes), and `Ayarlar` (TV Mirror Settings synced atomically with the mobile panel).
- **Resume where you left off:** Opening a test fetches fresh server history, restores saved answers & inline explanations, and jumps directly to the first unanswered question (or Q1 for review when finished).
- **Latest-only SQLite analytics & radar chart:** `data/study-history.sqlite3` tracks every attempt while `GET /api/study/history` computes module stats, review queues, and SVG spider/radar charts strictly from the **latest** answer per unique question. Re-solving wrong questions clears them from `wrong` and `review_count` cleanly.
- **All-option inline explanations:** Every answered question displays explanations underneath **all** options (`A–E`), keeping question and option font sizes locked (no layout shrink).
- **Granular context-aware reset:** Pressing `IR_RESET` (RC-5 `0x122` / `KEY_DELETE`) or `Delete` opens a calm confirmation modal defaulting to **İptal** (Cancel):
  - On a test row, inside a quiz, or on a focused `MODÜLLERDE ÇÖZ` button → resets **only that test**.
  - On a module row, `Yanlışlarımı Tekrar Çöz`, `Bu Dersin Verilerini Sıfırla`, or inside a review quiz → resets **that module**.
  - Global reset in `Ayarlar` uses the exact same confirmation modal.
- **Quiz & reader typography controls:** `VOL+` / `VOL-` zooms quiz text (`75%–150%`) with a brief percentage pill and zooms reader text (`75%–200%`). `CH+` / `CH-` adjusts reader column width (`50%–100%`).
- **Interactive `[[wikilinks]]` & Mermaid SVGs:** Pressing `◄` / `►` in the reader cycles only currently visible wikilinks (and visible end-of-note test buttons); `OK` opens an opaque tooltip anchored at the link with matching font size, smooth `rAF` scrolling, and sanitized pre-rendered Mermaid SVGs themed via `--pele-*` variables across all 4 mirror themes (`deu_black`, `deu_green`, `deu_light`, `sync`).
- **Note ↔ Test linking (`MODÜLLERDE ÇÖZ`):** `tools/link-notes-tests.py` maps topic tests directly onto matching notes via `data/study/note-test-map.json`, aligning topic test titles with their note titles while keeping mock exams (`deneme`) distinct. Returning from a note-launched test restores the exact scroll position.

## IR Remote Keymap (`config/ir/ayna_rc5.toml`)

| RC-5 Scancode | Linux Key | Action | Hub / Lists | Reader | Quiz |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `0x114` / `0x113` | `KEY_UP` / `KEY_DOWN` | `IR_UP` / `IR_DOWN` | Move focus | Smooth scroll (`0.325×` view); focus end CTA at bottom | Pick option / scroll answered explanations |
| `0x115` / `0x116` | `KEY_LEFT` / `KEY_RIGHT` | `IR_LEFT` / `IR_RIGHT` | Switch hub tile / `Vize`↔`Final` / setting value | Cycle visible wikilinks & test buttons | Previous / next question |
| `0x135` | `KEY_ENTER` | `IR_OK` | Open / activate | Open tooltip / jump to linked test | Confirm option / next question |
| `0x10a` | `KEY_BACK` | `IR_BACK` | Go back | Close tooltip / back to note list | Back to `Test Seç` or originating note |
| `0x125` | `KEY_ESC` | `IR_EXIT` | Exit to mirror | Exit to mirror | Exit to mirror |
| `0x130` | `KEY_M` | `IR_MENU` | Toggle Hub | Open Hub | Open Hub |
| `0x110` / `0x111` | `KEY_VOLUMEUP` / `KEY_VOLUMEDOWN` | `IR_VOL_UP` / `IR_VOL_DOWN` | — | Font zoom (`75%–200%`) | Font zoom (`75%–150%`) |
| `0x120` / `0x121` | `KEY_PAGEUP` / `KEY_PAGEDOWN` | `IR_CH_UP` / `IR_CH_DOWN` | — | Column width (`50%–100%`) | Scroll answered explanations |
| `0x101`–`0x105` | `KEY_1`–`KEY_5` | `IR_PICK` (`A–E`) | — | — | Select option `A–E` |
| `0x122` | `KEY_DELETE` | `IR_RESET` | Confirm reset for focused item/module | Confirm reset for focused test button | Confirm reset for active test/module |

## Exporting Notes and Question Banks

Personal study content (`data/study/`) is excluded from Git. To build your own bundle locally:

```bash
python3 tools/export-tests.py /path/to/test-bank data/study
python3 tools/export-notes.py /path/to/content/0-ybs-notlari /path/to/public/0-ybs-notlari data/study
python3 tools/link-notes-tests.py data/study
```

- `export-notes.py` preserves pre-rendered Mermaid SVGs, externalizes images as WebP/SVG under `data/study/media/`, extracts external wikilink targets into `data/study/refs/`, and narrows cleanup to `note-\d+\.json` so `note-test-map.json` is never deleted.
- Both `export-tests.py` and `export-notes.py` automatically invoke `link-notes-tests.py` when `note-test-map.json` exists.
- Question IDs are deterministic SHA-256 hashes, keeping `data/study-history.sqlite3` intact across re-exports.
