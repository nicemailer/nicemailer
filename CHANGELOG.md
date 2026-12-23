# Changelog

What changes for the users of NiceMailer, release by release. `make release` publishes the section of the version it builds as the notes of the GitHub release (`docs/app-bundle.md`, "Release notes").

How to write it:

- Each change that users can notice adds its entry under `## Unreleased`, in the same commit as the change. A change users cannot notice (refactoring, tests, documentation for developers) adds none.
- One line per entry, written for users: what they can now do or what no longer goes wrong, not how the code changed.
- Each entry starts with its theme in bold (`**Accounts:**`), and the entries of a theme follow each other.
- Within a group, the most visible and important changes come first. A change that only adjusts another one of the same section (a feature added, then changed before the release) is folded into it.
- Groups, in this order, only those that have entries: `### Added`, `### Changed`, `### Fixed`, `### Removed`.
- Before the release, one or two sentences under the version heading sum it up, ahead of the groups, and say what users must do, if anything.
- At a release, the commit that sets the new `version` in `Cargo.toml` renames `## Unreleased` to `## <version> — <YYYY-MM-DD>` and starts a new, empty `## Unreleased` above it.

## Unreleased

## 0.4.7 — 2026-12-23

Moving through your mail is much faster, and new keys go straight to the first or the last row of a list, or select up to it. A mail with broken HTML no longer blocks the synchronization of its account: the mails that were waiting behind it arrive by themselves after the update.

### Added

- **Mail list, Files, contacts, history, tags, groups:** `ctrl-shift-u` or ⌘↑ goes to the first row of the list, `ctrl-shift-d` or ⌘↓ to the last one, even in a list not loaded to its end.
- **Mail list, Files:** ⇧⌘↑ selects from the cursor to the first row, ⇧⌘↓ to the last one; one after the other, they select the whole list.

### Changed

- **Mail list:** Moving through the list is much faster, above all half a page at a time (`ctrl-d` / `ctrl-u`), however many conversations are loaded.
- **Files, contacts, history, tags, groups:** The cursor moves faster in these lists too.

### Fixed

- **Synchronization:** A mail with broken HTML no longer blocks the synchronization of its account while using a whole processor core; the older mails waiting behind it are downloaded again.
- **Reading:** The mail on the right follows the selected one while you hold `j`, `k` or `ctrl-d`; mails shown as HTML stayed blank until you released the key.

## 0.4.6 — 2026-12-21

Adding an IMAP account now shows how much space the mailbox will take on your Mac, and Synchronization status reports the disk space used by each folder. Text zoom is remembered across restarts, manual account setup prefills your email address as the user name, and saving or opening an attachment reuses an identical file already in your downloads folder.

### Added

- **Accounts:** Before adding a new IMAP account, Settings now shows an "On this Mac" section with the mailbox's message count, server volume, estimated compressed size on disk, available space on this Mac (with a warning when space is tight), and a collapsible per-folder breakdown.
- **Accounts:** The Synchronization status sheet (and `nicemailer sync status`) now shows the compressed disk space used on this Mac, both per folder and deduplicated for the account.

### Changed

- **Display:** Text zoom changed with ⌘+ / ⌘− (or the View menu and Settings > Appearance) is now remembered across restarts; ⌘0 or editing `ui.text_size` / `ui.status_bar_text_size` in `config.toml` resets it.
- **Attachments:** Downloading or opening an attachment checks whether an identical file (same name, MIME type and SHA-256) is already in the downloads folder: downloading reports it is already downloaded instead of creating duplicate copies, and opening opens the existing copy directly.
- **Accounts:** When an IMAP or SMTP server must be entered manually while adding an account, the user name field is now prefilled with the email address instead of being left empty.

## 0.4.5 — 2026-12-20

NiceMailer works more closely with AI, its own and your agent's: it writes follow-ups to mails that got no answer, applies all its suggestions for the Quarantine at once, and gives your AI agent ready-made requests. Replies not sent yet now show in their conversation, and new versions install by themselves when you quit.

### Added

- **AI:** After sorting the Quarantine, press ⌘A then Return to apply every suggestion at once (the status bar says so), or unmark a few first to leave them out. One `z` puts the whole sorting back.
- **AI agents:** NiceMailer gives your AI agent ready-made requests: sort my Inbox, what waits for my reply, follow-ups to send, summary of my mail, draft the replies of Todo, answer a mail that matters. Pick them in Claude Desktop from the "+" menu, or type `/mcp__nicemailer__` in Claude Code. They follow the rules of NiceMailer's own AI (the same folders, `[date]` and `[to complete]` for what is missing), and every conversation they name is numbered and linked: click the link, or say "open 4" where links cannot be clicked, as in Claude Desktop, and NiceMailer shows it. "Built-in AI or an AI agent?" in the documentation says which to use for what.
- **AI agents:** A reply your AI agent wrote says "Written by an AI agent" next to its buttons, in the conversation, so that you read it before sending it.
- **AI:** Follow up (`a` `f`, first in Waiting and Sent) writes three follow-ups to a mail that got no answer, signed as your reply will be; the one you choose starts the reply.
- **Reading:** A reply not sent yet is marked Draft in its conversation, with buttons to continue it or discard it, and Return opens it, ⌘⎋ discards it. Discarding also works on a draft written elsewhere, on your phone for instance: it goes to Deleted, and `z` brings it back. The list shows an icon before the subject of a conversation with a reply started: the Drafts icon for yours, sparkles for one your AI agent wrote.
- **Themes:** "Show the images", in the reader section of the theme editor, chooses which images of a mail show without pressing `i`: none (as until now), the attached images and documents, or all images. The last one tells the senders when you open their mails, and the editor warns you.

### Changed

- **Settings:** The AI and AI Agents tabs are now one, AI. It shows at a glance whether your provider is set up and which agents are connected; the key, the models and the test of the provider are behind "Configure…". The AI Agents menu of the app is gone: its three commands are in this tab.
- **Updates:** New versions are now downloaded silently in the background and installed automatically when you quit NiceMailer, without popping up an update window. **NiceMailer > Check for Updates…** still lets you check or install right away.
- **AI:** The example prompts that accept or decline a request write a greeting and a closing signed with your name, unless your signature already signs the reply, and `[date]` or `[to complete]` for what you must fill in. Examples already in your prompts folder stay as they are.

### Fixed

- **AI agents:** A new mail your AI agent drafts now has your signature, as in the app, and a draft from an address without a signature is signed with your name instead of not at all.
- **Reading:** A reply written elsewhere (by your AI agent, for instance) now appears at once in the open conversation, instead of only once you open it again.
- **Reading:** An automatic mail that resembles the previous ones from the same sender (a bank's notice for each transfer, a parcel's tracking) is no longer taken for a signature: the reader shows it in full, where its end, or all of it, was hidden. The footers such mails repeat now show too.

## 0.4.4 — 2026-12-16

The title line of the reader becomes much more configurable: in the theme editor, choose which buttons it shows (moves to Todo, Waiting or Archive, replies, the whole conversation…) and in what order, their size, whether they stay visible or appear when the pointer comes over the title, and whether the subject or your private title is shown large. Each option of the theme editor now explains what it does in its tooltip.

### Added

- **Reader:** The title line of the reader has buttons to move the mail to Todo, Waiting and Archive, shown only where the move is allowed. In the theme editor, choose a button for each folder, add spaces between groups and a spring that keeps what comes before it next to the subject, pick small, medium or large buttons, and show them always, dimmed, or only while the pointer is over the title.
- **Reader:** A button on the reader's title line shows the whole conversation (quotes, signatures, folded mails) or the simplified one, as `T` does; it shows only on a conversation with something hidden, and stays visible while on.
- **Reader:** In one column, a mail open in the whole window has a "‹" button before its subject that brings the list back, as Escape does: the mouse alone can now go back.
- **Themes:** The text of the mails has a color of its own, "Text of the mails" in the editor, apart from the interface: make it softer if it glares in the dark. Until you set it, it follows the text of the theme.
- **Themes:** "Transparent background", in the reader section of the theme editor, chooses when the white background of newsletters gives way to your palette: always (as until now), in dark mode only, or never.
- **Themes:** "Main title", in the reader section of the theme editor, can show the private title of a conversation large and the subject of the mail small above it, instead of the other way round.

### Changed

- **Themes:** Settings > Appearance opens faster: only the Fonts section is unfolded when it opens. A click on the title of a section unfolds it, and a search unfolds them all.
- **Themes:** The Geek theme puts the red, yellow and green buttons of the window in its status bar, as the other built-in themes do, which saves a line. Choose "Shown" for Title bar in your theme to keep the title bar.

### Fixed

- **Themes:** Pointing at the name of an option in the theme editor now shows what it does, where it shows in the window and what each of its choices does, in every language of the app. Until now the explanation did not appear.
- **Themes:** "Messages in cards" and "Initials of the senders" now do what they say: each message of the reader in a rounded frame, and the initials of its sender before it. The line under the title gives way to the first card. The Regular theme has both.
- **Themes:** In French, German or with a large text, the theme editor no longer slides over the list of themes, which could then not be clicked: a choice too wide for its row becomes a menu.
- **Themes:** Choosing one of your themes in the theme editor no longer marks every row as modified for a moment: only the values the theme writes get their dot.

## 0.4.3 — 2026-12-14

HTML mails now blend into your theme's palette, quotes are told apart from forwarded mails, and the people you accepted are shared between your Macs. If you use NiceMailer on several Macs, update each of them.

### Changed

- **Reading:** The white, pale grey or cream backgrounds of HTML mails now give way to your theme's palette, in cards and framed notes laid on a color too. Colored banners and buttons keep their colors.

### Fixed

- **Reading:** Forwarded mails and newsletters are no longer hidden as if they were quotes. A quote is hidden when the conversation already holds it; when it answers a mail you don't have, a "···" line says so, and a click shows it.
- **Reading:** A conversation now opens with its images when you chose `images` for the sender, even if the latest mail has none, and the files you sent are previewed too.
- **Reading:** A mail you sent keeps showing its attached images once you file it out of Sent, in Waiting for instance, when you chose `images` for your own address. `i` no longer says that you are not authenticated.
- **Reading:** The text of a message with a long web address or a wide signature stays under its subject instead of starting far to the left.
- **Reading:** Mails that claim a dark mode but stay white are now adapted to the dark theme like the others.
- **Several Macs:** The people you wrote to are now accepted on all your Macs, even when the mail you sent them is in an archive or a mailbox only one Mac has.
- **Several Macs:** A decision taken on an address before it first wrote to a shared mailbox now reaches the other Macs, with its first mail.
- **Several Macs:** Choosing Inbox for someone NiceMailer accepted by itself now counts as your own decision, shared with your other Macs.

## 0.4.2 — 2026-12-13

Themes now support reusable Light and Dark color palettes with instant live preview from `v` `p`, accounts can be distinguished by color in the list and picker, and folder icons can be enabled per theme. Nothing to do: existing themes and accounts keep working as before.

### Added

- **Themes:** Reusable color palettes (`palettes/`, 13 built-in palettes including GitHub, Catppuccin, Nord, Tokyo Night, Solarized, Gruvbox, One, Rosé Pine, Dracula, and Sepia) with separate Light and Dark choices. Pick a palette visually in Settings > Appearance (while still allowing per-theme color tweaks, reset when switching palettes), switch quickly with instant live preview from the Show menu (`v` `p`, with `⌘↩` for the current appearance only), or add custom/shared palettes by dropping `.toml` files into `palettes/`.
- **Themes:** Configure how account colors appear in the message list (`layout.account_colors`: off, unified views, or always; `layout.account_color_style`: left bar, background, or text), independently show or hide the account name on unified rows (`layout.show_account_name`), and show folder icons in the folder column (beside folder names) and in Everything (in place of folder names) (`layout.folder_icons`).
- **Accounts:** Assign an optional color (with opacity) to each account in Settings > Accounts (`color = "#RRGGBB"` or `"#RRGGBBAA"` in `accounts.toml`, or `nicemailer account set --color`). Configured colors appear in the Settings account list, the `@` account picker, and the message list.
- **Accounts:** For Infomaniak accounts (including custom domains hosted there), Settings now says an app password is needed and links to the guide, as for Gmail, iCloud and Fastmail.

## 0.4.1 — 2026-12-11

An AI agent can now file your mail and ask to send a draft, which leaves only once you confirm it. ⌘K opens a command palette, the reader shows the alias a mail used, and private replies to a list become conversations of their own. Nothing to do: the first start upgrades the database in a few seconds, then splits the existing list conversations in the background.

### Added

- **Command palette:** Press `⌘K` while reading a mail or writing a draft to open a palette of every action on that mail or draft, grouped by section, with each action's keys. A search finds actions in the sub-menus and AI prompts too.
- **AI agents:** An agent connected by MCP can ask to send a draft it wrote. NiceMailer shows you the mail as it would leave, in a window of its own: the recipients you never wrote to are marked, and each attached file shows the path it came from. Nothing leaves until you click Send (no key decides it, and the window never takes your keyboard), the undo delay still applies, and a request you do not answer expires after an hour. An agent may ask at most 10 times an hour, 3 at once.
- **AI agents:** Once you allow it in Settings > AI Agents, an agent connected by MCP can file your mail: move conversations (to the bin, Junk or Banned too), mark them read or unread, flag and tag them, and undo its own moves. It never lets a sender into your Inbox, never confirms a sender that may be forged, cannot undo what you did, and is limited to 200 conversations an hour to the bin, Junk or Banned.
- **Reader:** A mail sent from one of your aliases or received on one says so: "via billing" after its subject in the list, "via billing@…" with its recipients in the reader, even when it reached the alias in Bcc.
- **Reader:** The signature at the end of a person's mail (their name, then title, company, phones, logo) is now folded away even in their first mail, or when it changes from one mail to the next, in the text and HTML views.
- **Accounts:** In Settings > Accounts, each active IMAP account has a **Synchronization status…** button: its connection, the changes not yet sent to the server, the bodies still to download and the server folder of each role (the same as `nicemailer sync status`), with a **Refresh** button.

### Changed

- **Reader:** Private replies to a mailing list are now conversations of their own: when people answer your mail to a list directly to you, each exchange is filed and read apart from the list's conversation. The list's conversation names each private exchange under its title ("Private exchange with Alice"), each exchange names the list ("Private reply to a mail sent to Club"), and a click opens the other one. Existing conversations are split in the background after the update.
- **Reader:** In a conversation, a mail always comes after the one it answers, even when your reply was copied to Sent late, and a mail answering one that is missing from NiceMailer says so.
- **Replies:** A reply leaves from the alias the mail was delivered to, even when it reached it in Bcc or through a list, and a reminder of your own mail leaves from the address it was sent from.
- **Writing:** Inserting or editing a link in formatted mode is now `⌥⌘K`, so that `⌘K` opens the command palette everywhere.
- **Writing:** When you paste formatted text in formatted mode, the space between its paragraphs is kept as an empty line, including spacing set by the page's own CSS. Before, the paragraphs ended up glued together.

### Fixed

- **Sending:** A mail sent from an Outlook.com or Microsoft 365 account is kept once in Sent, not twice, and the answers to it join its conversation.
- **Reader:** A reply that copies the earlier mail under its "On … wrote:" line without quoting it, as Mail on iPhone and iPad does, now has that history folded away in the text view, instead of showing it as the sender's text.
- **Screening:** On servers that split their verdict into several headers, such as Infomaniak, a mail signed by its own domain is now recognised as authenticated instead of "not authenticated". This applies to the mails received from now on.

## 0.4.0 — 2026-12-10

NiceMailer now runs on Intel Macs, makes your own themes, keys and signatures from Settings, shares a mailbox's settings between your Macs, and gives AI agents your contact groups to keep. Nothing to do: a built-in theme you had changed becomes a theme of yours, « Clean (perso) », chosen in its place.

### Added

- **Install:** NiceMailer runs on Intel Macs (macOS 14 or later). Each release has a disk image for Apple Silicon and one for Intel, and each app updates itself with its own.
- **Themes:** Make your own themes in Settings > Appearance, with a live preview of the window and of a menu. Each value has its control (sliders, switches, color swatches for light and dark, fonts, the blocks of the bar dragged into place), with the parent's value back in one click, ⌘Z to undo, export and import. `v` `t` ends with "Edit Themes…".
- **Themes:** Your themes have a name of their own, and `nicemailer theme new | duplicate | set | unset | rename | delete | export | import` manages them from the terminal, without opening their file.
- **Several Macs:** A mailbox used from several Macs can share its settings between them: screening decisions, folder roles, tags, contact groups and conversation titles sync through a `nicemailer-sync` folder on the server. Turn it on in account setup or in Settings; `nicemailer config-sync status | refuse | accept | revert | push | verify` manages it from the terminal.
- **Several Macs:** The History names the Mac behind each change it received and filters by Mac (`f`, then `o` or a digit), and the status bar warns when a new Mac starts writing to a shared mailbox.
- **AI agents:** Connect Claude Desktop from the new AI Agents tab of Settings: see whether it is connected (or still points to an old copy of NiceMailer), copy the command for Claude Code or the configuration for another client, and open the History of what agents did. `nicemailer config protected` shows the agents' rights, which only the app changes.
- **AI agents:** An agent can keep your contact groups: create, rename, recolour or move one, add and remove people (by address or by conversation), list the members and their conversations. It cannot delete a group, and each of its changes is in the History.
- **AI agents:** The History shows each draft an agent creates, changes or discards, with its recipients and attached files (never its text), so you can check whom it prepared to write to.
- **Signatures:** Give each address of a mailbox its own signature in Settings > Accounts, where its other addresses (aliases, other domains delivered to it) are edited too. A new mail, a reply or a forward starts with the signature of the address it is sent from, under `-- ` and above the quoted mail; ⌥⌘F changes the address and its signature together, without moving the cursor.
- **Keys:** Change any key in Settings > Shortcuts, without opening `keymap.toml`: the keys of each action, of the menus `s` and `v` and of the key that opens each menu. Search by name or by pressing a key, and undo a key taken from another action.
- **Keys:** `nicemailer keymap add | remove | reset` does the same from the terminal: the file keeps its comments, the new keys apply at once, and the command says which action lost a key it took.
- **Status bar:** `v` `?` shows or hides the key next to each block of the bar, whatever the theme; NiceMailer remembers the choice.

### Changed

- **Conversations:** When two conversations that both have a private title become one, the title given most recently is kept, instead of the older conversation's.
- **Themes:** The four built-in themes can no longer be changed: you make your own from them. A `clean.toml` (or `geek.toml`, `regular.toml`, `minimal.toml`) you had changed becomes a theme of yours, « Clean (perso) », chosen in its place so that nothing looks different; one you never changed goes to the Trash.

### Fixed

- **Sync:** Body downloads and queued folder changes now check the folder and its IMAP `UIDVALIDITY` before writing to the mailbox or acting on the server, preventing stale operations from affecting the wrong message after a folder rebuild.
- **Sync:** Syncing recovers more cleanly after Mac sleep, transient connection drops, and servers that rename or refuse a folder during a pass, without hanging or losing progress.
- **Sending:** A sent message whose local save fails is no longer sent a second time on retry, and a draft whose remote copy is already gone no longer stalls draft synchronization.
- **Accounts:** OAuth2 sign-in now binds strictly to loopback with a timeout and per-attempt cancellation, Keychain updates no longer lose credentials on error, and server changes are re-verified across IPv6/port formatting differences.
- **Accounts:** Editing, deactivating, renaming or deleting an account named `perso` no longer interferes with the commented example in `accounts.toml`, and removing the last account keeps the template comments intact.
- **Themes:** Deleting the active custom theme file now falls back cleanly to the default theme, and an edit that breaks a theme's inheritance chain no longer disrupts other themes that extend it.
- **History:** A mail screened out of the Inbox shows once, "Sorted into …", instead of a second time as "Moved", and the mails screened together into one folder now share one row. In French, a screening now reads « Filtré » instead of « Trié ».
- **Keys:** Multiple keys assigned to the same action in `keymap.toml` now keep their declared order, reserved menu navigation names (`next`, `previous`, `choose`, `choose_alt`) are rejected as custom menu names, and multi-line `[folder_order]` lists are edited cleanly by Settings > Folders.

## 0.3.5 — 2026-12-07

A version updated by hand no longer refuses to open, and an account that cannot connect says why in Settings > Accounts too, even after a restart.

### Fixed

- **Updates:** A new version installed by hand (dragged into Applications rather than installed by the updater) no longer opens on "is not NiceMailer's core": the app restarts the core of the previous version on the new one, upgrading the mailbox if needed.
- **Accounts:** An account that cannot connect (a refused password, a server out of reach, a pause for too many logins) shows its error in Settings > Accounts too, not only in the window's bar, and the bar no longer forgets it when another account changes or when the app is restarted. An account waiting out a pause the server imposed for too many logins says so, with the time of the next attempt, even after NiceMailer restarts.
- **Accounts:** The same wrong password saved twice is said to be refused again, instead of the account then showing as connected.

## 0.3.4 — 2026-12-04

Settings has a Folders tab to rename the folders, choose their keys and their order, and a reply now says where the conversation goes after sending. A folder now has a single key in the whole app: if you changed keys in the `[quarantine]` or `[menu.move]` tables of `keymap.toml`, set them in `[menu.goto]` instead.

### Added

- **Folders:** Settings has a Folders tab: rename each folder and each screen of the `;` menu, choose its key, and drag the rows to change their order and the gaps between blocks, everywhere folders are listed. A key or a name already taken turns red as you type, and nothing is saved until it is fixed. It writes `config.toml` and `keymap.toml` for you, keeping your comments.
- **Folders:** The order of the folders and screens can also be set by hand in `[folder_order]` of `config.toml`, and the screens (Contacts, Tags, Groups, Files, History) renamed in `[folder_names]`.
- **Writing:** The headers of a reply have a line "Filing" saying where the conversation goes after sending; a click on it, ⌥⌘R, or Return once Tab reached it changes that folder without sending, so ⌘↩ then sends to it.

### Changed

- **Reading:** The sender's line ends with four icons: the address book (struck out when the sender is not in Contacts; a click opens the card, or creates it), every mail of the sender, the address copied, and whether a person or a robot writes. Each tooltip gives its key. `ctrl-c` now creates the card of a sender who has none instead of copying the address: `ctrl-y` copies it.
- **Writing:** The choices of ⇧⌘↩ use the keys and names of Settings > Folders for Archive, Waiting and Todo, and "leave it where it is" is no longer marked as a trial. The lines "From" and "Filing" of a reply say in a tooltip that a click changes them, with their key.
- **Settings:** The window can be made taller, to see more of a long tab (Folders, AI) at once.
- **Keys:** A folder now has a single key in the whole app, the one of the `;` menu: the move menu `m` and the direct moves of Quarantine use it too, so changing it in `[menu.goto]` of `keymap.toml` changes it everywhere. The `[quarantine]` and `[menu.move]` tables are no longer read.
- **Accounts:** While a new account is first synchronized, its empty Inbox says what it waits for instead of "No mail": the old mail being moved to Archive on the server, then the mail being imported, with how far each has gone (the status bar says the moving too).
- **Help:** The list of keys (`?`) starts with the menus of the bar, in the bar's order (`@` `;` `f` `v` `m` `s` `a` `?`): the keys the others depend on, together at the top.

### Fixed

- **Accounts:** The first account added to NiceMailer shows its Inbox at once: the list no longer stays empty, with no folder chosen, while the status bar says the mail is coming in.
- **Sending:** The mail you reply to is marked read when your reply leaves, here and on the server: it no longer stays unread when you pressed `r` right after opening it.
- **Drafts:** Removing the copy of a sent or abandoned draft from the server is no longer done again at every start, nor counted for ever among the changes to send in `nicemailer sync status`.
- **Drafts:** A new draft no longer takes the number of one just sent or abandoned, which could leave it out of the server's Drafts folder.

### Removed

- **Folders:** The folders of your mail server that have no role in the workflow are no longer shown in the folder column and the `;` menu, for now; their mail is still in All Mail, Everything and the search.

## 0.3.3 — 2026-12-03

The AI can now run on an API key of Anthropic, OpenAI, Google or Mistral, or on a local model (Ollama, LM Studio), chosen in a new AI tab of Settings. The Regular toolbar has been reworked and many fixes make sending, sync, screening and the reader more robust.

### Added

- **AI:** Settings has an AI tab: turn the AI on, choose the provider and the model used for each kind of work (fast, standard, powerful), save an API key (kept in the Keychain, never shown again), test the connection, and open your prompts folder. From the terminal: `nicemailer ai provider set`, `ai model set`, `ai models`, `ai key set | remove`, and `ai prompts examples`.
- **AI:** Besides Claude by its Claude Code subscription, the AI can use an API key of Anthropic, OpenAI (ChatGPT), Google (Gemini) or Mistral, a model run by Ollama on your Mac or your network, or any server that speaks OpenAI's format (LM Studio, OpenRouter…); the Settings list the models each one offers. ChatGPT and Gemini subscriptions through their CLIs stay unavailable (neither CLI can be run without tools yet).
- **AI:** Two example prompts to accept or decline what a mail asks for (an interview, an application, an invitation, extra work, a favour, an offer of a supplier or a partner): offered while editing a reply (`⌃I`), they propose three replies to choose from and insert the one you pick above the quotation; they are written once in your prompts folder, the first time Settings > AI opens it, commented, for you to adapt them and write your own.
- **App:** NiceMailer > About NiceMailer shows the copyright and links to the website, nicemailer.org (its French pages when the app is in French), and to the licence, the GNU AGPL v3.

### Changed

- **Themes (Regular):** Restructured the Regular toolbar: the `;` menu title now keeps a constant width on the far left and stays a clickable menu button with a downward chevron on non-folder screens too (Contacts, Tags, Groups, Files, History), followed by Account, Filter and Show at a fixed position (with active filter chips placed after Show so the controls never shift), messages and sync progress in the center, and Quarantine displaying a dedicated button (SF Symbol + name) for every sorting target alongside AI on the right. In narrow windows, Regular switches all toolbar buttons cleanly to icons alone (with tooltips) without truncating labels, and every clickable toolbar control now highlights on hover and while its menu is open.
- **Status bar:** In tall top bars (Regular and Clean), long compound messages (such as a move with a sender decision and undo hint) now break cleanly onto two lines, and simultaneous notices (such as an action message alongside a marked count) stack on two lines so both stay readable and leave more horizontal room for menu buttons. Whenever an action feedback message (move, send, undo…) is shown, it temporarily takes the place of persistent initial-import progress, which returns automatically once the feedback clears.
- **Navigation:** Pressing `u` (read / unread) on a single selected mail now also advances to the next mail in the list; when multiple mails are selected, all of them toggle while keeping the selection intact.

### Fixed

- **Security:** Incoming messages that claim to come from one of your own addresses now go through DMARC/DKIM authentication and are quarantined when authentication fails, instead of bypassing screening; attachment names also strip Unicode bidirectional override characters.
- **Reader:** Stronger HTML/CSS and tracking-pixel filtering blocks `position: -webkit-sticky`, obfuscated remote image URLs and quoted-attribute link spoofing, preserves non-image inline parts in the attachment list, and avoids crashes on malformed encoded headers, unclosed UTF-8 tags or extreme list numbering.
- **Reader:** A notice sent twice, word for word but for a name, a date or the greeting (the same bank statement for each of your companies, the same privacy notice for each of your addresses), is no longer taken for a signature: the reader shows it in full, where only its first line or its greeting was left.
- **Reader:** A wide newsletter whose CSS forces `html { width: 100% !important }` (600–640 px templates) now also fits the HTML view, instead of clipping on the right with a horizontal scrollbar.
- **Sending:** Large mails with attachments no longer time out over a slow upload connection, and SMTP servers advertising `AUTH=` (such as `AUTH=PLAIN LOGIN`) or internationalized addresses (`SMTPUTF8`) are now handled properly.
- **Sync:** New mail arriving at the exact moment `IDLE` starts is now picked up at once instead of waiting for the next renewal, concurrent flag updates no longer drop a body being downloaded, and an unavailable message (`NIL`) is no longer saved truncated.
- **Sync & Drafts:** Moving, flagging or deleting messages and drafts while actions are queued in the spool now keeps pending actions consistent, avoids dropping drafts during sync, preserves `undo` cleanly for first-time screening decisions, and uses safer atomic backups on schema upgrades.
- **Unsubscribe:** One-click unsubscribe now refuses unsafe local/private addresses and redirects that drop the one-click request (falling back to the browser instead), and reports errors in English rather than hard-coded French.
- **Search & Lists:** Full-text search now honours `-word` exclusions (including on privately titled conversations), pagination no longer emits empty trailing pages in History or panics on zero limits, and contact, file and tag listings are faster with new database indexes.

### Removed

- **Status bar:** Removed the **Status bar: bottom, top, hidden** (`v s`) item from the Show menu and the `window.status_bar_position` theme setting; the status bar is now always at the top of the window.

## 0.3.2 — 2026-12-02

Account settings have been redesigned to edit each account's display name, account name, and active/inactive state directly in `accounts.toml`, with status indicators in the sidebar, a collapsed password section, a one-time correspondents action, and a clear banner if configuration is refused. Wide HTML mails now fit cleanly without horizontal scrolling, the folder column in three-column view is resizable, and **Help > NiceMailer Help** opens the online documentation.

### Added

- **Accounts:** In Settings, each account's page is now organized into four sections: read-only address, editable settings saved directly to `accounts.toml` (name shown in "From", account name in the accounts list, and an Active / Inactive toggle that comments out or uncomments the account's IMAP and SMTP sections), a password section collapsed behind a **Change password** button until clicked, and a one-time **Correspondents** section shown only when Sent correspondents were not already accepted during setup, activation or mbox import (hiding once done, without changing existing decisions). A colored indicator in the accounts sidebar shows at a glance which accounts are active, inactive, or failing to connect, and a banner at the top of Settings (and in the window bar) explains when `config.toml` or `accounts.toml` is refused. Also available from the CLI as `nicemailer account set <key>` and `nicemailer account correspondents <key>`.
- **Layout:** In the three-column mail view (`v3`), drag the separator beside the folder list to resize the folder column; its width is remembered across launches, and `v r` resets it along with the mail list.
- **Help:** **Help > NiceMailer Help** opens the online documentation in your default browser (in French when the app runs in French, in English otherwise).

### Fixed

- **Reader:** In the HTML view, a mail wider than the theme's reading column (such as a 600 px newsletter in Clean) now widens its centered frame into the available reader space, and scales down to fit when the pane itself is narrower, instead of clipping on the right with a horizontal scrollbar.

## 0.3.1 — 2026-12-01

NiceMailer now has a Files screen (`;F`) that gathers every attachment of your mail, to find, preview and save them, and it can become your Mac's mail app, so that `mailto:` links open a new mail in NiceMailer. The images mode also previews attached photos, PDFs and Office documents, and many fixes make long or unusual mails display in full, with their signatures and quoted history folded away.

### Added

- **Files:** New Files screen (`;F`): every attachment of the current list, received or sent, to save (one file with `↩`, all the selected ones or as a single zip with the `s` menu, whose first row says how many files it saves), preview or open its mail. The Type… filter finds a file by its kind (PDF, text, image, spreadsheet…), even when it was sent without its proper type, as Word documents and photos often are. Marked rows are highlighted with a background fill, as in the mail list; saving a file again never overwrites the copy already in Downloads ("devis (2).pdf").
- **Mail:** NiceMailer can now be your Mac's mail app: choose **Make NiceMailer the Default Mail App…** in the app's menu, and `mailto:` links clicked anywhere open a new mail in NiceMailer, with their recipients, subject and text. A link asking to attach a file is not followed, and the app says so. `mailto:` links in your mails, and unsubscribing by mail, now open a new mail in NiceMailer instead of Mail.
- **Mail:** Give a conversation a private title with `ctrl-r` ("Pay the March invoice" for a mail titled "Re: suite"): the lists show it, with a small pencil, and the reader shows it above the subject. It stays on this Mac: replies, forwards and the evidence PDF keep the subject of the mail. `/` finds a conversation by its title, `z` undoes it, and an empty title gives the subject back.
- **Reader:** `i` (or the word `images` at the top of the mail) now also shows a preview of the attached photos, of the first page of the attached PDFs and Word documents, and of the first slide of PowerPoint presentations, above the attachment tiles, even on a plain-text mail; a click on a preview saves the file to Downloads and opens it. The messages of a conversation that hold such files unfold. Logos and signature icons get none, and nothing is ever previewed in Junk, Quarantine or Banned. `i` again goes back to the display you had before.
- **Reader:** An exchange that moved to another account (an old mailbox kept as an archive, then the new one) shows, under the title, a line to its other part: "Earlier in hey · 9 mails" or "Continued in bertes". A click, or Return on its row in `l`, opens it. Copies of the same mails in two accounts are not named.
- **Accounts:** An account that cannot connect (a refused password, most often) is now said in red in the window's bar, until it connects again; a click there opens its settings to give the password again.
- **Filters:** New With… attribute (`f`): the mails exchanged with a person, from them or to them. In French, `av` now reaches Avec… and `am` Avec ma réponse; in English, `wi` reaches With… and `wa` With attachments.
- **Filters:** New My last word / Their last word attributes: the conversations whose latest mail you wrote (to follow up), or someone else did.
- **Saving:** New `ui.export_directory` in `config.toml` (`~/Downloads` by default, `~` is your home): where the app writes the files you save — the attachments of the Files screen and of the Save menu (`s`), and a mail exported as .eml, text, Markdown or PDF.
- **Saving:** The PDF saved as "PDF with technical information" (`si`) now prints the mail's deep link (`nicemailer://m/…`, the one `l` copies) in its technical record, between the Message-ID and the date: the evidence names the mail as NiceMailer opens it.

### Changed

- **AI:** The panel of an AI answer (a summary, a proofreading, subjects, dates) has as much room around its text as the help, and more between its lines and paragraphs: an answer is easier to read.

### Fixed

- **Reader:** A conversation the app cannot read now says so in the reader, with the error, instead of showing "No mail" as if it were empty; and a fault in folding quotes or signatures, or in finding links, no longer keeps a whole conversation from opening: it opens without that step.
- **Reader:** A mail written in Gmail from an older one now shows its whole text in the HTML view, not only its first line.
- **Reader:** An HTML mail built from a newsletter template (Mailchimp and the like) is no longer cut at the height of the window: the whole mail shows and scrolls.
- **Reader:** The quoted history of a reply sent from HEY is now folded away, in the text view and in the HTML view, as for other mail apps.
- **Reader:** The signature and confidentiality notice of a mail written in Outlook are now folded away when the sender wrote their closing ("Bien à vous,") under them, in the text view and in the HTML view.
- **Reader:** The signature of someone who writes once in a conversation is now folded away when they sign their other mails the same way, in the text view and in the HTML view.
- **Reader:** In the HTML view, a click on the address book icon next to the sender now shows their card (or copies the address), as in the text view; it did nothing.
- **Writing:** A new mail whose sender you change to another account (`⌥⌘F`) now goes to that account's Drafts, here and on its server, instead of staying in the Drafts of the account it was started from.
- **Accounts:** The "New password" field of an account's settings can be typed in again: it was drawn with no width.
- **Status bar:** In a narrow window, the bar no longer cuts the name of the folder ("Qu…" in Quarantine): it first narrows its gaps, then shows Filter, Show and AI by their icon, with their name and key in the tooltip.

## 0.3.0 — 2026-11-26

NiceMailer now supports themes, with four built in: Clean (the default), Regular (a Mac-style window with a toolbar, like Mail), Geek (for IDE lovers), and Minimal (Clean with a monospaced font, showing emails as plain text).

We've also added a three-line message list, along with action buttons for emails and replies. Microsoft 365 and Outlook.com accounts now sign in through the browser, and the core and its clients now verify each other.

### Added

- **Themes:** Four built-in themes: clean (the default), regular (a Mac window with a toolbar, as in Mail), geek for IDE lovers and minimal (clean in a monospaced font, mails as text). Choose one with `v` `t` (Show, theme…) or `ui.theme` in `config.toml`; each is a file of `~/.config/nicemailer/themes/` you can change, and `nicemailer theme new` starts your own (docs/themes.md).
- **Themes:** After an update from NiceMailer 0.2 or earlier, the app keeps geek, the look it had: `ui.theme = "geek"` is written in `config.toml`, to remove or change.
- **Themes:** A theme also decides whether mails open in HTML or in text, how attachments are listed, the width of the text column, the buttons of the mail's title line and whether the window buttons sit in the status bar.
- **List:** Show the list on three lines per mail, as in Mail: sender and date, subject, the beginning of the mail. `v` `l` switches between one and three lines; the app remembers the choice and the list width of each.
- **Accounts:** Sign in to a Microsoft 365 or Outlook.com account in the browser, with no password: a "Sign in with Microsoft" button in the Preferences, `nicemailer account add` or `nicemailer account login <key>` in the CLI.
- **Accounts:** Change the password of an account from its page in the Preferences. For Gmail, iCloud and Fastmail, the Preferences say an app password is needed and link to the guide.
- **Reading:** Buttons on the title line of the open mail: reply to all (`r`), reply to the sender (`R`), forward (`F`) and flag; the key is in the tooltip.
- **Reading:** Mails in HTML follow the text size (⌘+ ⌘−) entirely: a mail in 12 pt Calibri from Outlook is no longer smaller than the text around it.
- **Writing:** The commands of a reply (send, attach, from, format…) are buttons under the subject. In Drafts, a click on the draft shown reopens it.
- **Install:** Install with Homebrew: `brew install --cask nicemailer/tap/nicemailer`, which also links the `nicemailer` command.
- **Keyboard:** `h` switches the open mail between text and HTML.
- **View:** **Reset columns width** (`v` `r`) puts the list column back to its standard width when it has moved.

### Changed

- **Menus:** The Display menu (`v`) is now Show, and Attributes is now Filter. Show's rows are grouped in four blocks (the mail, the columns, the presentation, the sort), and the row under the pointer is highlighted.
- **Reading:** The buttons of the title line (unsubscribe, text | html | images) look like those of a reply, show only their symbol, and come after what the line says instead of moving with it.
- **Keyboard:** The flag key is `I` instead of `*`.
- **AI:** Translation goes the right way by itself: a mail read into your language, a reply into the language of the mail received, a new mail into the language you choose.
- **Writing:** `⇧⌘T` also sets the format of the next replies, until it is pressed again.
- **Status bar:** The NiceMailer icon and the mode (NOR, PCK…) are gone: the bar starts with the account and the folder.
- **Window:** Tooltips show after 300 ms instead of about a second and a half.

### Fixed

- **Security:** The core and its clients (the app, the CLI, the MCP server of AI agents) verify each other's code signature: rights come from the signature, and a stranger is refused.
- **Security:** A client that floods the core is limited and can no longer lock the app out; an AI agent can no longer attach hidden or private files (`~/.ssh`, `.env`, `~/Library`…); a release app ignores the variables of its UI tests; a `data-dir` choice file that someone else could have written is ignored.
- **Accounts:** A password saved by one NiceMailer build is readable by the others: installing a release over a development build, or the reverse, no longer stops the accounts with "the Keychain refused the password".
- **Keyboard:** The main window no longer ignores every shortcut (`j`, `k`, `c`…) from launch.
- **Screening:** A mail sent from one of your accounts to another stays in the Inbox, even if that address was banned.
- **Menus:** A menu fits in the window: near the right edge it stays whole, in a short window it scrolls, and a second click on its block closes it.
- **Reading:** A mail without text says "no text" instead of "only quotes earlier messages".
- **Geek:** Secondary texts (dates, counts) have more contrast.
- **Updates:** The notes of an update show bold, code and links instead of their Markdown.

## 0.2.1 — 2026-11-21

### Added

- **Folders:** Give the folders your own names in `config.toml` (`[folder_names]`, e.g. `waiting = "En attente"`), and the views Work, All Mail and Everything too. English stays the default; the created file proposes the French names, commented out. Only the app shows them: the folders on the server keep their names.
- **Display:** Set the text size in `config.toml`: `ui.text_size` for the window and `ui.status_bar_text_size` for the status bar, applied as soon as the file is saved.
- **Sync:** While an account is synchronized for the first time, the status bar says how far it is: "Importing Inbox: 12,300 of 44,829", then the mails left to download. A large account no longer makes the app look frozen.
- **AI agents:** Each mail an agent reads comes with its link (`nicemailer://m/…`), to put in a note or an answer; paste a link to a mail in the conversation and the agent reads that mail.

### Changed

- **Links:** The link to a mail (`l`, then Return) names the mail itself, `nicemailer://m/3f9a0c2b7e41`, rather than its number in the database: pasted in a note, it opens the mail on every Mac that has it, and after a mailbox is imported again. Links copied before keep working on the Mac that made them.
- **Links:** In a conversation, the link to a mail (`l`) is the one of the message you are reading (`ctrl-k` / `ctrl-j`), and opening it shows that very message, unfolded, in the folder where the conversation is filed. The History screen opens its mails the same way.
- **Sync:** NiceMailer no longer limits each account to 10 connections an hour. It slows down only for a server that shows a block (refuses a login "for now", refuses the password it accepted, turns the connection away): it then waits from 15 minutes to 4 hours, and connects at most half as often from then on. `nicemailer sync status` shows the limit learnt; it survives a restart, and a new password ends the wait.
- **Accounts:** with a single account, the account switcher (`@`) no longer shows in the status bar, the key does nothing and the help leaves it out.
- **Display:** The default text size is 16 pt instead of 12, and 18 pt in the status bar. ⌘+ and ⌘− now last for the session only, and ⌘0 goes back to the size of `config.toml`.

### Fixed

- **Sync:** New mail no longer stops arriving for a while after the Mac has slept and woken a few times. A wake keeps the connections that survived the sleep, and replaces the others with a single login once the Mac has stayed awake 15 s; the limit of logins per hour now counts the time the Mac slept, so a wait for it ends when `nicemailer sync status` says.
- **Display:** In the classic theme, the sections of the sidebar (Working, Filing, Rejected, Technical) follow the app's language; they were always in French.
- **Keys:** In `keymap.toml`, a key given to an action of a menu (`f = "move.todo"` in `[menu.move]`) now replaces its default key: the menu and the folder column show it, and the default key no longer does that action. Before, both keys worked and the menus kept showing the default one. In the other tables, the default key still works, but the help and the status bar show yours.
- **Display:** The status bar always says the text size reached by ⌘+, ⌘− or ⌘0, also when the change comes from the View menu.


## 0.2.0 — 2026-11-20

First public and open-source release, with 19 languages, configurable keyboard shortcuts, and auto-update. New UI to add an account and an option to try it in "look-only" mode to test the app.

### Added

- **License:** NiceMailer is free software, under the GNU Affero General Public License, version 3.
- **Languages:** 17 new languages, following the language of macOS or the one chosen for the app: German, Spanish, Italian, Portuguese (Brazil and Portugal), Dutch, Swedish, Danish, Norwegian, Finnish, Polish, Russian, Ukrainian, Japanese, Simplified and Traditional Chinese, and Korean. These translations have not yet been reviewed by native speakers.
- **Updates:** NiceMailer updates itself and its background core. It checks once a day, or on demand with NiceMailer > Check for Updates….
- **Updates:** During an update or a mailbox upgrade, the app, the `nicemailer` command and AI agents say so and wait, instead of reporting that NiceMailer is not running. `nicemailer --wait` waits for the end; without it, the command exits with status 75.
- **Updates:** The mailbox is copied before each upgrade of its data format and put back if the upgrade fails: nothing is lost, and the previous version can still open it.
- **Writing:** A Bcc button at the end of the Cc line shows or hides the Bcc line.
- **Keyboard:** `Ctrl-D` and `Ctrl-U` move by half a page on the History, Contacts, Tags and Groups screens.
- **Keyboard:** Every key can be changed in `~/.config/nicemailer/keymap.toml`: move or remove keys, add your own for any folder or action, create your own menus. The help, the status bar and the menus show the keys in effect, and `nicemailer keymap check` validates the file.
- **Accounts:** Preferences (Settings…, ⌘,) with an Accounts tab: add an account from its address, password and name, list the accounts and change their order. NiceMailer finds the servers and asks for more only when needed.
- **Accounts:** Before an account is added, the Preferences show what will change on the server: the folders to create, and for each role a choice among the folders that already exist.
- **Accounts:** Add an account "only to look": NiceMailer shows its mail and changes nothing on the server. "Organize…" on its page, or `nicemailer account activate`, later creates the folders, archives the old mail and starts screening, without downloading the mail again.
- **Tags and groups:** Filter the list with Tag… and Group… in the attribute selector (`f`), including "without tag" and "without group".
- **Tags and groups:** In three columns, the groups are listed under the folders: a click filters the list, and the active groups are highlighted.
- **Tags and groups:** The open mail shows its tags and the groups of its sender after the subject.
- **Tags and groups:** `t` and `g` also remove a tag or a group, for one mail or a selection; with several mails, each row says how many have it.
- **Tags and groups:** Rename (`r`) or delete (`d`) a tag or a group from the Tags (`;T`) and Groups (`;g`) screens. Deleting a tag removes it from all its mails, on the server too.
- **Tags and groups:** The Tags screen shows one row per tag name, with its mails counted across all accounts.
- **Unsubscribing:** `unsubscribe.in_banned = true` in `config.toml` shows the unsubscribe button on the mails of Banned, to clean that folder of lists you once signed up to (off by default).
- **Command line:** `nicemailer core stop` and `nicemailer core start` stop and start the background core, and return once it is done.

### Changed

- **Window:** The title bar is shown by default. In the `config.toml` NiceMailer creates, the lines of the hidden title bar, call confirmation, AI and unsubscribing in Banned show the value that turns them on: removing the `# ` is enough.
- **History:** The History screen is readable: short dates, who did what in plain words, one row per batch that unfolds, and Return opens the mail in its current folder so an action can be corrected. Mails marked as read are hidden until you press `u`. `f` shows only the actions of one author: you, NiceMailer, the terminal or an AI agent.
- **Attribute selector:** All rows of `f` are visible at once, without scrolling, and grouped in pairs: Unread / Read, Flagged / Not flagged, From… / To…, Subject… / Text…, the two dates, Group… / Tag…, Human / Robot, attachments, your reply, conversations. "Answered" is now "With my reply".
- **Speed:** NiceMailer stays faster when the Mac is busy, after a restart or during a backup, and the synchronization holds up your actions less.
- **Command line:** `nicemailer mailbox check`, `upgrade` and `backup` work on the mailbox in use, without a folder to type; `--data-dir` names another mailbox folder. `backup` takes only the file to write.

### Fixed

- **Mail:** New mail no longer stays "(body not downloaded)" for up to an hour after the Mac woke from sleep a few times: its body comes within seconds, and at once when you open it.
- **Unsubscribe:** "unsubscribed" gives the day it was done, also when it was today; it gave only the time ("unsubscribed 09:57").
- **AI:** A prompt run right after typing in a reply reads the last words typed, and its answer applies; before, it could work on an older text and refuse to apply with "The reply changed since the AI read it".
- **Language and region:** Dates, sizes and numbers follow the app's language and the Mac's region: month names, date order (also when typing a date in the attribute selector), 12- or 24-hour clock, "251 ko", "1 234".
- **Language and region:** Counts read correctly in English and French: "1 mail", "1 attachment saved", and in French "0 mail".
- **Language and region:** Errors, including connection errors, are written in the app's language; the words of a mail server or of the AI are quoted as they came.
- **Keyboard:** Keys typed in the Preferences and in the open and save panels reach their fields, instead of running commands in the main window.
- **Replies:** The quoted history at the end of a reply is folded in many more languages: German, Portuguese, Dutch, Swedish, Danish, Norwegian, Polish, Russian, Chinese and Japanese, including Outlook headers and forwards.
- **Replies:** Replying from NiceMailer marks the mail as answered, also on the server, so other mail clients show it.
- **Replies:** "With my reply" also finds the conversations answered from a mail client that does not mark the mail: a reply of yours in Sent is enough.
- **Tags and groups:** The tag picker (`t`) lists the tags of every account; it could be empty for a mail of another account.
- **Tags and groups:** `g` adds the person the conversation is with, no longer yourself. Your own addresses can no longer be in a group, and those already there are removed.
- **Accounts:** When the SMTP server refuses the mailbox password, `nicemailer account add` keeps the account's server and says to save its own password, instead of creating the account without a server to send from.
- **History:** The list scrolls to the end of the log, with the keys and with the mouse wheel; the Contacts screen too.
- **Updates:** The app no longer stays without its core after a new version, signed differently, replaces the installed one.

### Removed

- **Interface:** The Theme menu and the Classic interface: NiceMailer always opens in its keyboard-driven interface.
- **Interface:** File > New Window and window tabs: a second window only mirrored the first. Windows with their own folder and selection will come back later.
- **Interface:** NiceMailer > Stop the Core, replaced by `nicemailer core stop`.

## 0.1.0 — 2026-11-16

First release, for testers. Apple Silicon Macs only, macOS 14 or later. No automatic updates: to update, download the new version and replace the app in Applications.

### Added

- IMAP accounts: servers found from the address, initial import of the mailbox, synchronization in both directions, new mail pushed by IDLE.
- A core that keeps running in the background when the app is closed: mail keeps arriving and being sorted, pending sends leave.
- New mail screened at reception: people and robots told apart, sender authentication checked.
- A folder workflow driven by the keyboard, with a decision on each sender and undo.
- Simplified display of conversations: quotes, signatures and copies hidden.
- Replies with a text or formatted editor, sent through SMTP with an undo delay.
- AI assistance through your own `claude` command-line tool.
- Import of a whole mailbox from an mbox file.
- Links to a mail (`nicemailer://m/<id>`) to paste in notes, for example in Obsidian.
- The `nicemailer` command-line client, inside the app (`Contents/Helpers/nicemailer`).
- English and French.
