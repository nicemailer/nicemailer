# The Files screen

`;F` (uppercase, like `;T` for Tags) opens the Files screen: every attachment of the mail list, to find a document without knowing which mail it arrived in. The screen is common to the three themes (`ui.md`, "Un thème est une présentation"): same keys, same content, only the look changes. The specification is `specifications/fichiers.md`.

## The perimeter: the current list, frozen

At entry, the screen takes what the mail list shows and freezes it: the view ("all" or an account) and the folder, the virtual folder (Work, All Mail, Everything), or the list of a tag, a group or a contact; the search (`/`) and the attributes (`f`). The list's own sort and the marked mails (`J`/`K`) are not taken: Files is for looking, not for acting on marked mails.

The perimeter shows in the status bar as removable chips, in this order: the folder ("Archive"), the tag, group or contact listed, then the search and the attributes. A click on a chip (or its `×`) removes it and widens the list; removing the folder's chip goes to All Mail of the view (Everything would bring back Deleted, Junk and Banned, which one almost never looks for; choose Everything with `;e` before opening Files to include them).

What changes on Files (a chip removed, an attribute added, the `/` filter) never touches the mail list: back on it, it is as it was left. Each entry recomputes the perimeter from the list of the moment, and the `/` filter starts empty.

## What is listed

One row per attachment, only for the messages that themselves satisfy the criteria (folder, From, To, mail dates, text, tag, group…): with "From: alice", the files Bob attached in the same thread do not appear. Files you sent are listed next to those you received when the perimeter contains your mails: a mail is yours by the rule of the mail list (one of the mailbox's addresses sent it, or it is in Sent or Drafts), wherever it is filed — a reply filed with its conversation in Archive is still a file you sent. The From / To column shows `→` and the first recipient for them, and the Received / Sent attributes keep one way. To see what you exchanged with someone, use **With…** ("with: Helen": the files Helen sent you and those you sent her); From… keeps its strict meaning ("from: Helen" lists only what you received from her). The `/` search and a contact's list already cover both ways.

Excluded:

- the images shown in the HTML body (`cid:`), the same rule as the attachment tiles — an "inline" image no HTML shows stays listed; the rule is applied by the core, in the same place as for `MessageView.attachments`, so the screen and the tiles never diverge;
- duplicates: the same file attached to a reply (same conversation, same name, same type, same size), or the same message in several folders or accounts, gives one row, kept on its oldest occurrence in the list — the message that brought the file, the one "go to the mail" opens. An older occurrence that is not listed (outside the perimeter, or not matching the criteria) hides nothing: a file you sent and got back attached to the answer shows in the Inbox; with "From: bob", the file Bob attached shows even if Alice sent it first. The core decides it at query time, not when the body arrives, so the order in which the bodies are downloaded, a deleted mail or two conversations merged never leave a file hidden or listed twice;
- small images: `image/*` under 20 KiB (logos, signature icons). While some are hidden, the help line says how many ("37 small images hidden · f to show them"; "999+" beyond 999).

A mail whose body has not been downloaded yet has no known attachments; its files appear as soon as the body arrives.

## Columns and sort

Date, Name (cut in the middle, extension kept, as the tiles; without a name, "Unnamed" plus the extension deduced from the MIME type), From / To (for a file received, the sender: the contact's name, else the address; for a file you sent, a muted `→` then its first recipient, To before Cc, named the same way: "→ Helen Martin", the arrow of the mail list), Subject, Size (right-aligned, system format: "1.2 MB"), Type (the tile's icon and the localized category: image, PDF, text, spreadsheet, presentation, archive, audio, video, code, calendar, contact, mail, file). The category is computed by the core (`AttachmentKind::of`), so the Type… filter applies in the paginated query: by the extension first, then by the MIME type, so that a file sent as `application/octet-stream` keeps its category. Every category has its extensions:

| Category | Extensions | Else, MIME type |
|---|---|---|
| image | jpg, jpeg, png, gif, heic, heif, webp, tif, tiff, bmp, svg, ico | `image/*` |
| PDF | pdf | `application/pdf` |
| text | txt, md, rtf, doc, docx, docm, odt, pages, html, htm | `text/*`, Word and OpenDocument text types |
| spreadsheet | xls, xlsx, xlsm, numbers, csv, tsv, ods | types naming a spreadsheet or Excel |
| presentation | ppt, pptx, pptm, pps, ppsx, key, odp | types naming a presentation or PowerPoint |
| archive | zip, gz, tgz, bz2, xz, zst, 7z, rar, tar, sit, dmg | zip, gzip, bzip2, xz, zstd, tar, 7z, rar |
| audio | mp3, m4a, aac, wav, aif, aiff, flac, ogg, opus | `audio/*` |
| video | mp4, m4v, mov, avi, mkv, webm | `video/*` |
| code | swift, rs, py, js, ts, json, xml, yaml, yml, toml, sh, css, c, h, cpp, java, go, rb, php, sql | JSON, XML, JavaScript, CSS, shell, SQL |
| calendar | ics | `text/calendar` |
| contact | vcf | `text/vcard`, `text/x-vcard` |
| mail | eml | `message/rfc822` |
| file | anything else | anything else |

An HTML file is a text: attached to a mail, it is a page to read (a receipt, a saved article), not source code.

Default sort: by date, newest first. Click a column header to sort by it, click again to reverse (an arrow in the header shows the column and direction); on the keyboard, the sort block of the `v` (Show) menu lists Date, Name, From / To, Size, Type instead of "by received / by modified" — choosing the current sort reverses it. The From / To sort is on the name shown, without the arrow: a file sent to Helen sorts with the files received from her. The sort is per window and lasts until the app is relaunched. Ties: by attachment id, in the direction of the sort, so the order is stable between pages (a tie broken by date would make the core sort a whole group of equal keys, every PDF of the Type sort, instead of walking an index and stopping after a page). In a narrow window, the Subject narrows first and is hidden below 40 points, then From / To, then the Name — never below 12 characters; Date, Size and Type keep their width. The columns always fit in the list: beside the reader (`v2`, `v3`), the list keeps at least the width they need (340 points plus its margins), even if the reader gets narrower.

## Keys

| Key | Action |
| --- | --- |
| `j`/`k`, arrows | next / previous row |
| `ctrl-d` / `ctrl-u` | half a page down / up (the next pages load before the cursor reaches the end of what is loaded) |
| `ctrl-shift-u` / `ctrl-shift-d`, ⌘↑ / ⌘↓ | the first / last file; the pages not loaded are read first, and any other key stops the wait |
| `J`/`K`, ⇧-arrows | mark and move |
| ⇧⌘↑ / ⇧⌘↓ | mark from the cursor to the first / last file, and go there; what is not loaded is read first |
| `↩` | save to the `ui.export_directory` folder (`~/Downloads` by default, [configuration.md](configuration.md)), reusing an existing copy when one with the same name, MIME type and SHA-256 is already there (and never overwriting a different file: "devis (2).pdf") |
| `⌘↩` | save (or reuse the existing copy), then open with the default app (beyond 5 files: saved, not opened, and the status bar says so) |
| `s` | the Save menu — same key and icon as on the mail list: the `s` block of the status bar (or toolbar) shows its `square.and.arrow.down` icon on Files too, and a click on it opens the same menu. On Files its two rows are: `f` all the selected files (the marked rows, else the current one), saved one by one like ↩; `z` as one zip archive ("Attachments.zip", never overwriting: "Attachments (2).zip"), built by the app with the system's `zip` from the files extracted by the core (`get_attachment`), two selected files with the same name staged under distinct names. The `f` row says how many files it saves, in its label ("The 3 selected files", singular at 1); the `z` row keeps its plain label |
| `o` | go to the mail that carries the file of the current row (even with marks): it opens in its folder, as a `nicemailer://m/<key>` link; Escape comes back to Files, on the same row, with the same perimeter, marks and scroll (once you went to another folder or list from that mail, Escape is the list's own again); a second Escape returns to the mail list |
| `space` | Quick Look preview, on the core's cache of attachments (`get_attachment`), never in Downloads. Without marks it shows the current row's file and follows the cursor (`j`/`k`), fetching each file when the cursor gets there; with marks it walks the marked rows, as in the Finder (the cursor moving onto a marked row shows it). The panel does not take the keyboard, so the keys keep acting on the list; `space` again or Escape closes it |
| `/` | filter on the file name (case- and accent-insensitive, accents written on capitals or decomposed as macOS writes file names included); Return closes the line and keeps the filter as a chip |
| `f` | the usual attribute selector, plus Type… (one or more categories, combined with "or", wanted or excluded) Small images (shows the images under 20 KiB), and Received / Sent (one direction only; each replaces the other; chips "received", "sent") |
| `esc` | closes a panel, then drops the marks, then returns to the mail list as it was |

The actions apply to the marked rows, else to the current one — except `o`, which is the current row only. A marked row is shown as in the mail list: with a background fill, not a recolored text. The help line of the screen reminds: `↩ save · ⌘↩ save and open · s: save menu · o go to the mail · space preview · / name · f filter`; the key list (`?`) adds them in a "Files" group.

## Mouse

A click selects the row and clears the marks; a double-click saves, as ↩ does. The click acts at once, without waiting for a possible double-click. ⌘-click toggles the mark; ⇧-click marks the range. At the end of the hovered and current rows, two icons drawn over the end of the Type column, where the category's symbol stays: save (arrow down) and go to the mail (envelope). Each acts on its own row, marks or not, and puts the cursor there. The right-click menu: Save, Save and open, Preview, Go to the mail. It acts on the row right-clicked, never on the cursor's: that row alone when it is not marked, the marked rows when it is (except Go to the mail, always the row itself).

## Reading column (`v2`, `v3`)

In two or three columns, the reader shows the message that carries the file of the current row, unfolded, and scrolls to its tiles. The mail is not marked read, unlike a selection in the mail list: one only browses files. The read waits 150 ms without a cursor move (anti-bounce), so that a held `ctrl-d`/`j` does not send a `get_thread` per row. The list reloads after each event of the core (a synchronization sends many); a reload that leaves the cursor on the same row does not read the mail again, so it never delays the reader. In one column, nothing more: `o` leads to the mail. The separator between the list and the reader can be dragged, as beside the mail list; the Files list keeps a width of its own (two thirds of the window, a third for the mail, until dragged; remembered across launches), so dragging it on one screen does not move it on the other. It never gets narrower than its columns need, nor leaves the reader less than 260 points. `v` `r` (Reset columns width) on Files puts back the two thirds.

## Core and contract

`list_attachments` (`nm_api::method::LIST_ATTACHMENTS`, `docs/contract.md`): the same perimeter parameters as `list_threads` (one of `folder_id` / `folder_ids` / `everything`, plus `filter`), then `name`, `kinds`, `not_kinds`, `small_images`, `direction` (`received` or `sent`), `sort`, `ascending`, and the opaque `cursor` / `limit` (200 by default, 500 at most). The result is a page of `AttachmentRow` (attachment, message, thread, folder, account, date, filename, MIME type, kind, size, sender name and address, `sent` and the first recipient's name and address for a file you sent, subject, link key), a `next_cursor`, and, with the first page only, `hidden_small_images` (counted up to 1,000; the next pages have the same count and leave it out). Saving and previewing reuse `get_attachment`. The screen reloads its page in the same cases as the mail list; the cursor stays on the same attachment, or goes to the next one if it left the perimeter.

Not exposed to the MCP agent (outside its allowed methods), and no dedicated CLI command in this version: `nicemailer call list_attachments …` is enough.
