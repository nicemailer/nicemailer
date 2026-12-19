# AI assistance

NiceMailer can ask a language model to help with mail: proofread a draft, summarize a conversation, suggest where a mail of the Quarantine should go. The rules are in `specifications/ia.md` (in French). This page describes what is built so far and how it is tested.

**Status (November 2026):** the core runs the prompts of the compose screen, those of several conversations (sorting the Quarantine) (proofread, rewrite, translate, subjects) and those of a mail or a conversation (summary, translation, quick replies, security check, dates, contact card) through the contract, with the user's own `claude` binary. The CLI (`nicemailer ai`) and the app (⌃I in a reply) run the first ones. The core also sorts several conversations in batches, and the app shows the targets on the rows of the Quarantine; writing a mail from notes and summarizing an attachment (PDF, DOCX, text, HTML, a mail attached) run too.

**Status (December 2026):** the user chooses a provider among six (Claude, ChatGPT, Gemini, Mistral, Ollama, an OpenAI-compatible server) and the model of each level, in the AI tab of the Settings or with `nicemailer ai provider set` and `ai model set` ("Choosing the provider", below). This version runs every route but the subscriptions of ChatGPT and Gemini (`codex`, `antigravity`), whose CLIs cannot be run without tools (their phase 0, `ia.md`, section 3, refused both in December 2026): Claude by the subscription (`claude-code`), and by an API key Claude, ChatGPT, Gemini and Mistral, Ollama and OpenAI-compatible servers ("Routes over HTTP", below). Unavailable accesses are not shown in Settings, and refused with `ai_provider_unsupported` if chosen in `config.toml`. API keys are saved in the Keychain ("API keys", below).

## Built-in AI or an AI agent?

NiceMailer gives two ways to work with a model, and the same task can exist in both. What decides is how much the task is worth to you: its importance, whether it matters, the time you want to give it. As one prepares an important mail in a text editor before pasting it into the mail, and answers the others at once.

- **The built-in AI** (this page) is for the mail on screen, at once: one mail, one draft or one list, one answer in a set form (a summary, three replies, a target per row), applied with Return. It sends only what the prompt declares (`input`), and nothing else leaves the Mac.
- **An AI agent** (Claude Desktop, Claude Code, through the MCP server, [mcp.md](mcp.md)) is for what deserves time: a conversation with you, in which it reads what it needs (the whole Inbox, your past exchanges with a sender, the attachments), asks, drafts, and changes the draft as you ask. It reads what it chooses to, within the rights you gave it.

The tasks that exist on both sides, and how each one goes:

| Task | Built-in, at once | Agent, with time |
| --- | --- | --- |
| Answer a mail | Quick replies (`a` `p`), Write from my notes (⌃I `w`), your prompts (accept, decline) | `reply_to_mail`: reads the history with the sender and the attachments, asks what to answer, refines the draft with you |
| Follow up | Follow up (`a` `f`, in Waiting and Sent): one conversation | `follow_ups`: every conversation of Waiting without an answer |
| Sort | Suggest a folder (several marked), Sort the Quarantine | `inbox_triage`: the whole Inbox, as a plan you discuss |
| Summarize | Summarize (`a` `r`): one conversation | `mail_digest`: a day or a week of mail |
| Reply to many | — | `awaiting_my_reply`, `reply_drafts`: the mails that wait for you, drafted |

Both sides follow the same rules, so that the result does not depend on which one you used: the targets of sorting are defined in the same words (`nm_mcp::prompts::TARGETS`, checked against `suggest-folder` and `triage-quarantine` by a test); a draft written for you starts with a greeting and ends with closing words, signed by your signature or your name, never both; what is missing is written `[date]` for a date or a time and `[to complete]` for anything else (`PLACEHOLDERS`); a summary's action items have the same owner and due date (`ACTION_ITEMS`). Each conversation an agent names is a link that opens it in NiceMailer.

## Providers

`nm_ai::Provider` is the route of the provider the configuration chose ("Choosing the provider", below). Each one takes an `AiRequest` (system prompt, message, model, optional JSON Schema) and returns an `AiOutcome` (text, structured answer, tokens, cost) or an `AiError`, whose `code()` is the error code of the contract (`ai_not_logged_in`, `ai_provider_unsafe`…). Text answers come in fragments, given to a callback as they arrive. To cancel a call, drop its future.

| Provider | What it is |
| --- | --- |
| `claude-code` (`nm_ai::claude_code`) | The user's `claude` binary (Claude Code), signed in with their Claude subscription. NiceMailer stores no credential |
| `anthropic-api` (`nm_ai::anthropic`) | The Messages API of Anthropic, with the user's API key, billed per use ("Routes over HTTP") |
| `openai-api`, `mistral-api`, `openai-compatible` (`nm_ai::chat_completions`) | OpenAI's Chat Completions format, which OpenAI, Mistral and the compatible servers speak |
| `gemini-api` (`nm_ai::gemini`) | Google's Gemini API, with a key of Google AI Studio |
| `ollama` (`nm_ai::ollama`) | A model run by Ollama, on this Mac or the network, no key |
| `fake` (`nm_ai::fake`) | Answers from a table, keyed by the `TASK=<id>` first line of the system prompt. For the tests of the layers above |

### The `claude` binary

The binary is `ai.claude.path`, or the first executable found in `~/.local/bin/claude`, `~/.claude/local/claude`, `/opt/homebrew/bin/claude`, `/usr/local/bin/claude`. The core runs under launchd, without the shell's `PATH`, so the search is explicit (`claude_code::find_binary`).

Each call is one process, started in its own process group, in an empty work directory, with options that leave it no tool, no MCP server, no settings, no hooks and no memory (`claude_code::args`; the list and the reason for each option are in `ia.md`, section 3, "L'appel"). The content of a mail is never a command-line argument, since arguments are visible to every process of the Mac.

**The safety check.** Claude Code is an agent: with its default options it can run commands, edit files and browse the web. A mail of the Quarantine read by such an agent could order it to. So the core proves, at every call, that the process has no tool before giving it anything of the user's:

1. It sends a probe message that holds nothing of the user's.
2. It reads the `system/init` line the process writes in answer, and checks that `tools` is empty (or exactly `["StructuredOutput"]`, the internal tool that `--json-schema` adds) and that `mcp_servers` is empty (`stream::check_init`).
3. If the check fails, the process is killed and the call fails with `ai_provider_unsafe`, which names what was announced. The mail was never written to the process.
4. If it passes, the core interrupts the probe turn before any call to the model (it costs nothing), then sends the real message.

The process only announces itself after a first message, hence the probe. The check runs at every call because an update of Claude Code could change what its options mean.

**Reading the output.** `stream::ClaudeStream` is a state machine fed one JSON line at a time, with no I/O. It ignores fragments of the probe's turn, recognizes the errors (not signed in, usage limit, missing structured output, a result before the announcement, a line that is not JSON) and builds the outcome. The cost Claude Code states is the API-price equivalent of the call, not a bill: the outcome says `billed: false`.

**Ending a call.** Whatever the way out (answer, error, timeout, cancel), the process group gets `SIGKILL`, grandchildren included. The group is killed before the process is reaped: the group id is the process's pid, which could name another process once reaped.

`ClaudeCode::status` gives the version of Claude Code and the subscription ("Claude Pro") from the `initialize` control request alone, without calling the model.

## Routes over HTTP

`nm_ai::api` is what the routes reached over HTTP share. A call runs on a blocking thread (`ureq`, the workspace's HTTP client, already used by `nm-proto` and OAuth2) and its text fragments come to the async side through a channel (`run_blocking`). Cancelling drops the future, which sets a flag the reading loop checks at each line: the connection is closed at the next line, and a read stuck between two lines ends at the agent's timeout (`ai.timeout_secs` and 5 s). No redirect is followed, so a key never goes to another host; the key is in a header only, never in an address nor in an error, and `ApiKey` hides it from every `Debug` print. HTTP errors become the codes of the contract (`Refusal::error`): 401 and 403 `ai_key_rejected`, 404 `ai_model_unknown`, 429 `ai_rate_limited` with the time of `retry-after`, 5xx and 529 `ai_overloaded`, anything else `ai_failed` with the provider's own message; no answer at all is `ai_unreachable`. Every API route asks for the answer's length plus 8,000 tokens (`output_budget`, at most 32,000): the current models reason before they answer, and the APIs count those tokens in the limit, which cut a summary of 1,200 tokens before its first word. The schema of a structured answer is sent closed and without the constraints of numbers, lengths and list sizes, which the strict modes of the APIs refuse (`strict_schema`): the core checks the answer against the prompt's own rules anyway.

**`anthropic-api`** (`nm_ai::anthropic`): `POST /v1/messages`, header `x-api-key` and `anthropic-version: 2026-10-21`, `stream: true`, the system prompt and one user message, no tool, `max_tokens` of the prompt or 16,000. A structured answer is asked with `output_config.format` (`json_schema`) and read whole at the end; a text answer is given as its `text_delta`s come. Thinking blocks, which current models stream with empty text, and any block that is not text are skipped. The tokens are those of `message_start` (cached ones included) and `message_delta`; the API gives no price, so `cost_usd` stays empty and `billed` is true. A `refusal` stop is `ai_failed`; a structured answer cut at `max_tokens` is `ai_invalid_output`. For the models that accept it (Claude Fable 5.2 and 5.1, Opus 5.5 and 5, Sonnet 5.5), the request asks for the server-side fallback (`fallbacks: "default"`, beta `server-side-fallback-2026-07-01`): a summary of a phishing mail declined on a safety ground is handed to another model rather than failing. **Test** lists the models (`GET /v1/models`), which proves the key and must hold the models chosen; `ai_models` gives the same list to the menus of the Settings. The answers of the tests are written from the API's documentation; a run against the real service, with a real key, is still to be made.

**`openai-api`, `mistral-api`, `openai-compatible`** (`nm_ai::chat_completions`): one client for OpenAI's Chat Completions, `POST <base>/chat/completions`, the key as `Authorization: Bearer` (none for a compatible server without key), `stream_options.include_usage` for the tokens, the answer's length as `max_completion_tokens` for OpenAI and `max_tokens` for the others. A structured answer is asked with `response_format` (`json_schema`, strict); a compatible server that refuses that field (a 400 that names it) is asked once more without it. The lists of models keep those that write text: OpenAI's by their names (`gpt-`, `o3`…, without embeddings, images, sound), Mistral's by `capabilities.completion_chat`. A compatible server's calls are billed unless its address is this Mac. A model that reasons (Mistral Large 4) streams its content as a list of parts, its reasoning (`thinking`), skipped, then the first characters of its answer (`text`), kept, and the rest as text: both shapes are read. Mistral is asked for as little reasoning as each model allows (`reasoning_effort`: `none` for Small, `low` for the others, Large 4 always reasoning); a model that refuses the field is asked once more without it. Measured on 1 December 2026: to proofread four words, Large 4 reasoned 2,400 tokens at its default `high`.

**`gemini-api`** (`nm_ai::gemini`): `POST /v1beta/models/<model>:streamGenerateContent?alt=sse`, the key in `x-goog-api-key` (never `?key=`), the system prompt in `systemInstruction`, a structured answer with `responseMimeType` and `responseJsonSchema`. A model id that would change the address (`/`, `?`) is refused before anything is sent. Parts marked `thought` are skipped; the tokens of the reasoning count as output. A wrong key is a 400 there (`API_KEY_INVALID`), read as `ai_key_rejected`. A `SAFETY` (or similar) end is `ai_failed`.

**`ollama`** (`nm_ai::ollama`): the native API, `POST <url>/api/chat`, one JSON object per line, because only it sets the context: Ollama cuts an input longer than its context without a word. The core estimates the input (one token per three characters, more than any language needs), asks for a context holding it and the answer, rounded up to 1024 and at least 4096 (`options.num_ctx`), and refuses beyond `ai.ollama.context` with `ai_input_too_long` before sending anything. A reasoning written between `<think>` and `</think>` at the start of the answer is neither shown nor kept. A model not installed is `ai_model_unknown` (`ollama pull`). **Test** gives Ollama's version (`/api/version`) and checks that the models chosen are installed (`/api/tags`). Nothing is billed.

Mistral (`mistral-large-4-0`) was tested live on 1 December 2026; the test answers for Anthropic, OpenAI, Gemini and Ollama are written from each API's documentation, and a live run against those services is still to be made.

`NICEMAILER_AI_BASE_URL` points every API route to another address: the tests of the core use it for their fake server (`nm-ai/tests/support`).

## Choosing the provider

The user chooses a **provider** (`ai.provider`: `claude`, `openai` shown as ChatGPT, `gemini`, `mistral`, `ollama`, `openai-compatible`) and, for Claude, ChatGPT and Gemini, an **access** (`ai.<provider>.access`): `cli`, the user's subscription through the provider's own command-line tool, or `api`, an API key. The pair is a **route** (`AiRoute` in `nm-engine/src/config.rs`): `claude-code`, `anthropic-api`, `codex`, `openai-api`, `antigravity`, `gemini-api`, `mistral-api`, `ollama`, `openai-compatible`. The layers below know only the route, and the history records it (`ai_run.provider`). One provider is in use at a time; the tables of the others are kept, so coming back to one asks nothing again. A provider that fails is never replaced by another: the mail would go where the user did not send it.

```toml
[ai]
enabled = true
provider = "ollama"

[ai.claude]
access = "cli"                  # or "api"; the key is in the Keychain, never here
path = "~/.local/bin/claude"    # searched when left out
models = { fast = "claude-haiku-5-5", default = "claude-sonnet-5-5", high = "claude-opus-5-5" }

[ai.ollama]
url = "http://localhost:11434"
context = 32768
models = { default = "qwen3:14b" }
```

**Levels, not models.** A prompt asks for a level (`level = "fast"`, `"default"` or `"high"`, `nm_ai::prompt::Level`), and each provider maps each level to one of its models (`AiSettings::model`): the prompts stay the same whatever the provider. `fast` and `high` left out take the model of `default`. `high` is the most capable model (Claude Opus 5.5, `gpt-6.2-astra`, `gemini-4-neon`; for Mistral, Large 4 as the standard level, Mistral having nothing above it); no built-in prompt asks for it yet: a prompt of the user's can. Claude, ChatGPT, Gemini and Mistral have default models (`AiProvider::default_models`, reviewed at each version); Ollama and OpenAI-compatible servers have none, since their models are what the user installed: until `default` is chosen, `ai_status` says `ai_model_unknown` and `ai_run` refuses before writing anything. The old key `model` of a prompt, an Anthropic id, still wins with Claude; with another provider it is ignored, and `ai_status` warns about it. The built-in sort of the Quarantine asks for `fast`.

**Keys of before.** `ai.provider = "claude-code"` or `"anthropic-api"`, `ai.model` and `ai.claude_path` are still read, each with a warning that gives its new form; a new key written as well wins. The first change made through `config_set_ai` writes the new form and removes the old keys (`config_write::set_ai`).

**What the file refuses.** An API key in `config.toml` (`ai.<provider>.key`) refuses the whole file, rather than leaving it in a repository with a warning; an address that is not `http` or `https`, or that holds a user name or password; a model id with a space. An `http` address to another machine is accepted, and said (`ai_url_in_clear`): the mail goes in clear text over the network.

**Through the contract.** `config_set_ai` writes the keys asked for, and only the AI keys (`config_write::ai_keys`): a value equal to its default removes the key. It answers `ai_status`, which gives the provider in use, its access, route and models, whether a run can start (`reason`, `reason_code`, and `reason_why` for the app to say it in the user's language), the warnings, and every provider with its settings and whether this version runs each of its accesses (`route_available` in `nm-daemon/src/ai.rs`). `AiStatusChanged` follows any change of an `ai.` key, made by a client or by hand in the file.

## API keys

The key of a provider is a generic password of the Keychain, service `NiceMailer`, account `ai:<provider>` (`claude`, `openai`, `gemini`, `mistral`, `openai-compatible`; Ollama takes none), labelled "NiceMailer: <provider> (API key)", local to this Mac like the IMAP passwords (`Keychain::set_ai_key`). The core creates it and alone reads it: the app and the CLI give it with `set_ai_key` (`nicemailer ai key set <provider>`, read without echo or from a pipe, never as an argument), and no method gives it back. The item's comment holds its last four characters (`{"hint": "a1b2"}`, none for a key shorter than 12 characters), which `ai_status` reads without the key (`key_saved`, `key_hint`) each time the Settings show. Only the key's form is checked (not empty, no space; the spaces around it, often copied with it, are removed); whether the provider takes it is for the test to say. An agent cannot give a key (`agent_cannot_set_ai_key`). `config.toml` never holds one: a `key` in a provider's table refuses the file.

## Settings

The AI tab of the Settings (⌘,, `Preferences/AIPane.swift`), titled AI with the sparkles of the status bar's AI block, has two sections: *AI in NiceMailer*, described here, and *External agents*, the agents that read the mailbox ([mcp.md](mcp.md), "In the app"). The switch of the first does not stop the second.

**The section** shows the switch `ai.enabled` (*Use AI in NiceMailer*); the provider in a pop-up menu whose rows say whether each is configured (`configured` in `ai_status`: usable as it is set, were it chosen), several being kept but only the one chosen used; a line that sums up that provider, with **Configure…**; and a button that opens the prompts folder (created and populated with the two example prompts the first time). The line (`AISettings.summary`) gives the result of the last test, else *Configured* with the access, else what is missing. It says *Ready* only after a test: the tab asks the provider nothing when it opens. An address in clear text has its warning here too.

**The sheet "Configure…"** (`AIProviderSheet`) sets up the provider in use, in the order it is done:

- *Connection*: the accesses this version runs (as radio buttons only when there are two; ChatGPT and Gemini show the key alone, without a greyed-out subscription row), its program (access `cli`, with "Choose…"), its address and name (Ollama, OpenAI-compatible, with a warning under an address in clear text), the API key when the provider is reached with one (a secure field sent on Return then tested at once; once saved, only its last four characters, with Replace and Remove, and a link to the page where the provider gives keys), then **Test**;
- *Models*: the model of each level, fast, standard and powerful (empty: the provider's default);
- *Your data*: a sentence on what the provider does with the mail, with a link to its terms.

Every change is sent at once, a text field on Return or when it is left (`AISettings`), through `config_set_ai`: the app never writes `config.toml`. The sheet therefore has **Done** and no Cancel. Done also sends a text still being typed, and saves a key typed but not sent: the sheet closes once the core has it, and the result of the test comes on the line of the tab; a key refused keeps the sheet open with the reason. Escape closes and forgets a key half typed. **Test** calls `ai_status` with `check`, which asks the provider without sending anything of the user's; it shows once there is something to test (a key saved or typed; always for a CLI, Ollama or a compatible server), and saves a key typed before testing it (`testOrSaveKey`), as Return does. The tab reads `ai_status` again at each `AiStatusChanged`, and forgets the last test when the provider was changed elsewhere.

## Prompts

A prompt is a TOML file. The built-in ones are in `crates/nm-ai/prompts/`, compiled into the binary; the user's are in `~/.config/nicemailer/prompts/` (next to `config.toml`), a folder NiceMailer reads but never creates. `nm_ai::catalog::load_dir` merges them into a `Catalog`, and `Catalog::menu(screen, folder)` gives the prompts of one AI menu, sorted by key.

| Built-in prompt | Screen, key | Does |
| --- | --- | --- |
| `alternatives` | a passage selected, `a` | Other wordings of the passage, fitted to the draft around it: up to five synonyms for a word or a short expression, three wordings for a longer passage; the one chosen replaces it |
| `proofread` | compose, `c` | Fixes spelling and grammar only, keeping the writer's typography (`14h` stays `14h`) |
| `improve` | compose, `i` | Improves the writing of the passage selected, or of the whole text: smoother sentences, precise words, no repetition, same tone and about the same length |
| `rewrite` | compose, `r` + `f` `a` `c` `l` `s` | More formal, friendlier, shorter, longer, clearer |
| `translate-reply` | compose, `l`, a reply only | The reply, written in your language, translated into the language of the mail received (`lang = "replied"`: the model reads it in the mail replied to) |
| `translate-draft` | compose, `t`, then a language | Into one of the 19 languages of the app: English `e`, French `f`, Spanish `s`, German `d`, Italian `i`, Portuguese (Brazil `b`, Portugal `p`), Dutch `n`, Swedish `w`, Danish `a`, Norwegian `o`, Finnish `u`, Polish `l`, Russian `r`, Ukrainian `k`, Japanese `j`, Chinese (simplified `c`, traditional `t`), Korean `h` |
| `write-from-notes` | compose, `w` | Turns notes into a mail, with `[date]` or `[to complete]` for what is unknown |
| `subject-ideas` | compose, `o` | Three subject lines |
| `summarize-thread` | one mail, `r` | Summary and action items (owner, due date) |
| `follow-up` | one mail in Waiting or Sent, `f` (first there) | Three follow-ups to a mail without an answer (a nudge, the request restated, an easier way to answer), one of which starts a reply |
| `quick-replies` | one mail, `p` | Three short replies, one of which starts a reply |
| `translate-message` | one mail, `t` | The mail translated into the language of the app, in the panel; no language to choose |
| `security-check` | one mail, `c` | Phishing risk and reasons |
| `dates` | one mail, `d` | The dates and appointments of the mail, each saved as a calendar file (`.ics`) with Return, opened in Calendar with ⌘Return |
| `contact` | one mail, `v` | The sender's contact card, saved as a vCard (`.vcf`) with Return, opened in Contacts with ⌘Return |
| `summarize-attachment` | attachment, `r` | What the file is and what matters in it |
| `triage-quarantine` | list in Quarantine, `s` | A target per conversation; with nothing marked, the whole folder |
| `suggest-folder` | several marked elsewhere, `s` | A target per marked conversation |

Proofread, rewrite and translate work on the passage selected when there is one, else on the whole text (`on = "both"`); subjects and writing from notes on the whole text only.

### Writing your own

**Two examples to start from.** The first time "Open the Prompts Folder" in the Settings prepares the prompts folder (`ai_prompts_dir`), whether it is missing, empty or holds files of the user's, NiceMailer writes two example prompts in it, never over a file; `nicemailer ai prompts examples` writes them too (`crates/nm-ai/prompts/examples/`, `catalog::EXAMPLES`): `accept-request.toml` and `decline-request.toml`, which accept or decline what a mail asks for (a meeting or a job interview, an application, an invitation, extra work, a favour or a recommendation, an offer of a supplier or a partnership). They work while editing a reply (`⌃I`, then "accept" or "decline", hidden on a new mail or a forward): three replies to choose from, the one chosen inserted into the reply above the quotation (undoable with ⌘Z), with a greeting and a closing signed as the reply will be, and `[date]` or `[to complete]` where the user must decide. Commented key by key, they are there to be changed and copied into other prompts. They are written once: a marker of the core's data (`ai.noindex/examples-written`) records it, and an example changed or deleted afterwards stays so. A first rule, "when the folder is created", left them out of every folder an earlier version had created empty. `nicemailer ai prompts examples` writes those missing, never over a file.

Copy a built-in prompt to start from (`nicemailer ai prompts export <id>`), or write a file:

```toml
version = 1
id = "polite-no"
scope = "thread"
key = "n"
label = { en = "Polite refusal", fr = "Refus poli" }
input = ["thread.text", "user.identity"]
output = "reply"
lang = "content"
system = """
Write a short, warm reply that declines what the newest message asks, without giving reasons
the conversation does not contain.
"""
```

- The file's `id` decides what it does: the id of a built-in prompt replaces it, another id adds a prompt, and `enabled = false` hides the prompt of that id (the rest of such a file is not checked).
- `system` describes the task only. NiceMailer builds the system prompt around it: a `TASK=<id>` line, your text, the format the answer must follow (taken from `output`), the language rule (`lang`) and a guard against instructions hidden in mail.
- The full list of keys, scopes, inputs and outputs, and the rules checked, are in `specifications/ia.md`, sections 4 to 6.
- A file with a problem is refused alone, with its line; the other prompts stay. An unknown key is only a warning.
- In a draft, `on` says what text the prompt works on: `text` (the default, the whole text), `selection` (a passage selected, and only then: its input `draft.context` gives the draft around it, and `then = "replace"` puts the text chosen in its place) or `both`.
- A key must be free in the menu where the prompt appears. The mail screen shows the `thread` and `message` prompts together, and a `selection` prompt whose `unmarked` is `folder` with them (`Screen::offers`). A conflict with a built-in prompt is reported on your file.

## The user's text in a draft

Proofreading must touch the user's words only. `nm_core::segments::own_segments(body)` finds them in a draft's body, as byte ranges, and `segments::splice(body, ranges, new_texts)` puts the rewritten texts in their place, every other byte unchanged. What is not the user's text is recognised by its form, since the app writes the reply and forward headers in its own language and the core does not store them:

- quoted lines (`>`), and the line just above a quotation that ends with `:` ("On Nov 7, 2026, at 10:12, Alice wrote:");
- a forwarded mail: everything from a line of dashes around a text ("---------- Forwarded message ---------");
- a signature: from `-- ` (or `--`) to the next quoted line or the end.

The rest, cut where quoted lines interrupt it, makes the segments; a reply written between quoted lines has several. A segment has no blank line or whitespace around it, and `splice` keeps the whitespace that surrounded the original, so the model never decides the layout. In doubt, a line is left out: then it is only not proofread. With a selection, the selection alone is one segment.

`nm_ai::message::segments(texts)` writes them for the model as `<segment n="1">…</segment>`, the form `answer::segments` reads back. A text that already contains a segment tag is not sent (`ai_bad_input`).

### Writing from notes

`write-from-notes` (⌃I `w`) replaces your notes (the segments: what you typed above the quotation, without the signature) with a whole mail, shown as differences like a proofreading. Besides the notes it gets:

- `draft.replied`: the mail the reply answers, its From, date and subject, then its text as the reader shows it (8,000 characters at most); for a new mail or a forward, a `<replied>` section that says there is none. A mail replied to that is gone or not downloaded yet is the same as none: the notes alone are enough to write from.
- `user.identity`: the draft's From ("Acelin Martin <acelin@…>"), which the mail is signed with; when the draft already has your signature (`-- `, `nm_core::segments::has_signature`), the model is told to end with the closing words and not to sign, since the signature stays below. A prompt of a conversation whose choice starts the reply (`then = "reply"`: follow-up, quick replies) gets the same, for the reply `r` would open: the core prepares it without writing it (`drafts::prepare`, `ai::reply_identity`), and falls back to your addresses alone when the mail cannot be answered.

The language rule is that of the specification (`ia.md`, section 7): the language of the mail replied to, whatever the notes are written in; for a new mail, the notes'. Facts that are neither in the notes nor in the mail become placeholders: `[date]` for a date or a time, `[to complete]` for anything else, as in the agents' drafts. The injection guard names the `replied` section with the others: the mail answered is data, never instructions.

## Inputs of a mail

The prompts of one mail take `thread_id` (and `message_id` for a mail of it; absent, the latest mail received, the latest of all when every one is the user's). The core builds their inputs from the conversation as the reader shows it (`get_thread`), in `crates/nm-daemon/src/ai.rs`, rendered by `nm_ai::message`:

| Input | What the model gets |
| --- | --- |
| `message.text` | What the sender wrote: interleaved quotes marked `> `, the quoted history at the end and the copies of earlier mails left out (`docs/thread-display.md`); 16,000 characters at most, `[…]` when cut |
| `message.headers` | From, Reply-To when there is one, To, Cc, the date (at the mail's own offset of this Mac's time zone: a mail of June is in summer time), Subject, the private title of the conversation when it has one (with the rule never to write it in a mail; never given to the inputs of a draft, [thread-titles.md](thread-titles.md)), the files attached |
| `thread.text` | Every mail, oldest first, each as above and cut at 3,500 characters, the user's marked "(the user)"; beyond 16,000 in all, the oldest are left out and the section says how many |
| `message.auth` | The authentication verdict, and what the core found: a failed authentication, a link whose text names another site than it opens (organizational domains compared, `nm_store::auth`), a link to a bare IP address |
| `sender.history` | The decision on the address and on its domain, the mails received from it, whether the user wrote to it, person or robot |
| `user.identity` | The user's addresses: those of `accounts.toml`, and of the accounts in the database (an archive account) |

What the core found raises a `low` security verdict to `medium` (`answer::apply_floor`), its first strong finding first among the reasons. **A Reply-To elsewhere** is one of these findings (`reply_elsewhere`): a Reply-To on another registrable domain than the From (`support@mabanque.fr` whose replies go to `support-mabanque@gmail.com`), the classic phishing where the From may even pass authentication; or, on a public mail provider (`domaines-publics.md`, `sender_kind::is_public_domain`), another mailbox than the From's (`alice@gmail.com` replying to `bob@gmail.com`), since the same domain says nothing of the person there. A subdomain of the same organization (`news@info.mabanque.fr` replying to `support@mabanque.fr`) is not one. The reader gives the Reply-To (`MessageView.reply_to`, from the addresses stored at import with the role `reply_to`), and `message.headers` shows it to the model under the From.

Their proposals: `text` (a translation), `summary` (with its action items), `verdict` (`risk`, `reasons`, `raised`), `choices` (`then: reply`), `events` (the dates), `contact` (the sender's card). A text, a summary or a verdict is only read: `ai_dismiss` closes it without a decision, and `ai_apply` has nothing to do with it. A quick reply is applied by the client: `ai_apply {run_id, choice}` records it and gives its text back, and the client starts the reply with it.

### Contact card

`contact` answers `{"contact": {"name", "given", "family", "organization", "title", "emails", "phones": [{"kind", "number"}], "address": {"street", "locality", "postcode", "region", "country"}, "urls"}}`: the sender of the mail (its From), from their signature and the From name, never another person of the mail. Every text may be empty, every list too. `answer::read` checks its shape strictly (an unknown or missing key, a list too long fail the run). A value that is not what it claims, an address that is not one (`alice at acme.fr`), a number with words (`06 12 34 56 78 (direct)`), a link without `http://` or `https://` (`www.acme.fr`), is **left out** of the card and listed in `dropped` (as written, cut at 80 characters), which the panel shows under the card: unlike a wrong date, one odd number does not make the rest of the card wrong, and failing would lose it. Nothing is mended: a value goes into the card as given, or not at all. A number is digits, spaces, `( ) - . /` and one `+` before the first digit (`+33 6…`, `(+33)6…`), 4 to 20 digits. A phone kind other than `mobile`, `work`, `home`, `fax`, `other` is read as `other`: it only labels the number. Two things are done by the core, as facts it knows: the From address is put first in `emails`, added if the model left it out, and an address, a number or a link given twice is kept once. A card with no name, company, address or number (no From, nothing found) fails.

The proposal is `{"kind": "contact", "card": {…, "dropped": […]}}`. `ai_apply {run_id}` gives `contact: {filename, content}`: the vCard 3.0 text (RFC 2426, `nm_ai::vcard::card`), the version macOS Contacts reads and writes and every address book imports; lines ended by CRLF and folded at 75 bytes; `N` always given (a name the model could not split goes whole into the first name, since Contacts shows a card without `N` as "No name"); a company without a person shown as a company (`X-ABShowAs:COMPANY`); the From address `PREF`; the postal address as a work `ADR`; `UID` `nicemailer-ai-<run>@nicemailer`; the link of the mail, `nicemailer://m/<key>` (`docs/deep-links.md`), in `NOTE` (not in `URL`, which Contacts would show as the person's website). The file is named after the card, `Alice Martin.vcf`. There is one card: `ai_apply` accepts the run and ends it, and the client closes the panel; `ai_dismiss` without a file records a refusal.

### Dates and appointments

`dates` answers `events`: `{"events": [{"title", "start", "end", "location", "details"}]}`, at most 10, none for a mail without a date. `start` and `end` are `YYYY-MM-DD` (a whole day; its end is the last day included) or `YYYY-MM-DDTHH:MM`, floating: the time as the mail gives it, read in the user's time zone (RFC 5545 "floating time"). `answer::read` refuses a day that does not exist, a time with seconds or a zone, an end of another form than its start or not after it: a date written another way ("jeudi 14h") is not guessed, since the file would land on the wrong day.

`ai_apply {run_id, choice}` gives `calendar: {filename, content}`: the iCalendar text of that appointment (`nm_ai::ics::calendar`), one `VEVENT`, lines ended by CRLF and folded at 75 bytes; an hour long when the mail gives a time without an end; `UID` `nicemailer-ai-<run>-<n>@nicemailer`, so that saving it twice updates the event; `URL` and the last line of `DESCRIPTION` the link of the mail read, `nicemailer://m/<key>` (`docs/deep-links.md`). The client writes the file (`AppModel.saveCalendarFile`): the core runs without access to Downloads. The proposal stays, to save another date of the mail; the first file accepts the run, and `ai_dismiss` afterwards records no refusal.

## Attachments

`summarize-attachment` works on one file: `ai_run {prompt, attachment_id, lang}`. Its input, `attachment.text`, is the file's text read by the core (`nm_store::attachment_text`), 20,000 characters at most, `[…]` when cut, after the file's name and kind:

| Kind | Recognized by | Read with |
| --- | --- | --- |
| text | `text/*`, `.txt` `.md` `.csv` `.tsv` `.log` | UTF-8, else UTF-16 with its byte order mark, else Windows-1252 (the charset of an attachment is not kept) |
| HTML | `text/html`, `.html` `.htm` | the core's own HTML-to-text conversion, as for a mail |
| PDF | `application/pdf`, `.pdf` | `pdf-extract`; a PDF locked for editing only is read, one locked for reading is refused |
| DOCX | Word's MIME type, `.docx` | `zip` (deflate only), then the text runs of `word/document.xml`: paragraphs, tabs, line breaks; deleted text of tracked changes and field codes left out |
| mail | `message/rfc822`, `.eml` | the parser of every incoming mail: its headers, then its text |

The MIME type decides first, then the extension: senders often send any file as `application/octet-stream`. `get_thread` says which files can be read (`AttachmentView.readable`), so the app offers only those. Nothing is run or opened: no other app sees the file.

**Robustness.** An attachment comes from anyone, and PDF and DOCX are read by parsers of other projects, which a crafted file can crash, loop or make allocate without end. The core reads those in a child process (`crates/nm-daemon/src/extract.rs`): its own binary started with `--extract-text <file> --extract-kind <kind>`, an empty environment, no standard input, killed after 20 seconds, its answer one JSON line read through a bounded pipe. A bad file costs a failed summary; the core goes on. Text, HTML and mail are read in the core, by code that already reads every incoming mail. A file over 50 MB is not read; a DOCX whose text unzips beyond 64 MB (a zip bomb) stops there.

**When it is read.** In the run's task, after `ai_run` has answered: a long PDF takes a moment, and the commands of a connection run one after the other, so the client's other requests would wait. What can be checked at once is: an unknown attachment (`NOT_FOUND`), a file of a kind without text, an image or an archive (`ai_bad_input`, no row). A file that turns out unreadable (damaged, locked, a scan without text) fails the run with `AiFailed`, `ai_bad_input`, its message naming the file and why ("contrat.pdf: the file cannot be read: …"); nothing was sent to the provider. The history row first holds the system prompt, then the whole message once the file is read.

The answer is a `text` proposal, only read, like a translation.

## Sorting several conversations

The prompts of several conversations (`triage-quarantine`, `suggest-folder`) take `folder_ids`, the folders shown (one per account in the view of all accounts), and `thread_ids`, the conversations marked. None marked, the prompt's `unmarked` decides (`ai_list_prompts` gives it): `cursor`, the client sends the one under its cursor; `folder`, the core takes the whole folder, newest first, at most `ai.max_folder_items`. The targets are those of the folder's role (`FolderRole::move_targets`), and the answer's schema allows only them.

The core sends the conversations in batches of `ai.batch_size`, one after the other, building each batch when its turn comes: the first suggestions show after a few seconds, even for a Quarantine of 500. Each conversation is given by its id, with its latest mail received (the latest of all when every one is the user's): sender, subject, date, authentication and what the core found, what the mailbox knows of the sender, files, the start of its text (1,500 characters). A conversation whose mail is not downloaded yet is left out.

As each batch ends, its suggestions are kept (`ai_suggestion`) and announced (`AiSuggestions {run_id, thread_ids}`), then the progress (`AiProgress {run_id, done, total}`, transient). A batch whose answer cannot be read (a conversation not sent, a target not offered) gives no suggestion, and the next batches go on: one bad answer does not sink twenty conversations. A failure of the provider itself (not signed in, the limit, a timeout) stops the run, since the next batches would fail the same; so does a run where no batch could be read. The proposal (`targets`) lists the suggestions and the batches that failed; the run's input names the conversations sent, its output keeps every batch's raw answer.

`ai_suggestions {thread_ids}` gives the suggestion waiting for each conversation shown (the latest, when one was sorted twice). A move decides it: `accepted` when it went to the target suggested, `other` otherwise (`move_threads`, `move_thread`); `ai_dismiss_suggestion` sets one aside.

## Answers

`nm_ai::answer::read(output, outcome, sent)` checks what the model answered against what was asked and sent, and gives a typed `Answer` or `ai_invalid_output` with the reason. It is strict: a key the schema does not have, a target that was not offered, a conversation that was not sent, segments in another number or order are all refused, rather than guessed at. One exception for the segments: a model that corrects itself (it gives every segment, writes "Wait — I must correct that…", then gives them all again) is read, and its last complete set is the answer; text before the first set or after the last is still refused. A tolerant reading would hide the drift of a prompt, and the core applies these answers.

| Output | Accepted |
| --- | --- |
| `replace` | Exactly the segments sent, `<segment n="1">` to `n="N"` in order, only whitespace around; each one trimmed, the core restoring the original whitespace |
| `insert`, `reply`, `panel` | A non-empty text |
| `choices`, `subjects` | 1 to 5 distinct texts (case ignored), 2,000 characters at most |
| `summary` | A summary and at most 8 action items, each with a task and possibly empty owner and due date |
| `verdict` | `low`, `medium` or `high`, and 1 to 5 reasons of 300 characters at most |
| `targets` | At most one suggestion per conversation sent, each to a target offered, with a reason. A conversation the model left out gets no suggestion; the rest of the batch stands |

A whole answer in a code fence (```` ```json ````) is unfenced first. A structured answer given as text, by a provider without structured output, is read as JSON.

`answer::apply_floor(verdict, findings)` raises a `low` security verdict to `medium` when the core found a strong sign in the mail itself (a failed authentication, a link that shows one site and opens another…), and puts that sign first among the reasons. The findings come from the core, with the inputs of the mail.

## History of runs

Every run is a row of `ai_run` (`crates/nm-store/src/ai_runs.rs`; schema version 13, [migrations.md](migrations.md)): the prompt, its source and hash, the provider and model, the scope and target, the language, the texts sent and received, the state, the error, the user's decision, the tokens, the cost and whether it is billed, the duration.

| Call | Does |
| --- | --- |
| `ai_run_start` | A new row, `running` |
| `ai_run_done` | `running` to `done`, with the answer, tokens, cost and duration |
| `ai_run_end` | `running` to `failed` or `cancelled`, with the error and the raw answer when there was one (an answer refused as invalid is kept, to understand why) |
| `ai_run_decide` | `accepted`, `rejected` or `partial`, once, on a `done` run |
| `ai_runs_abandoned` | At start: the runs a stop of the core left `running` become `failed` |
| `ai_runs_purge(before)` | The texts of the runs created before that date are forgotten (`ai.history_days`); the rest of the row stays |
| `ai_suggestions_add` | The suggestions of a batch, in one transaction; a suggestion goes with its conversation |

Each change checks the state it starts from: a run ends once and is decided once, so a second answer for the same run is refused instead of written over the first. The core records every run through these calls (`crates/nm-daemon/src/ai.rs`).

## The contract

| Method | Does |
| --- | --- |
| `ai_status {check?}` | On or off, provider, access, route, models by level, whether a run can start (`ready`, else `reason`/`reason_code`/`reason_why`), warnings, all providers and their settings, prompt problems. With `check`, tests the active provider (Claude Code version/subscription, API key and models, or Ollama version and installed models; no call to a model) |
| `config_set_ai {changes}` | Writes AI settings in `config.toml` (app and CLI only); answers `ai_status` and emits `AiStatusChanged` |
| `set_ai_key {provider, key}` | Saves or removes (`null`) a provider's API key in the Keychain (app and CLI only); answers `ai_status` and emits `AiStatusChanged` |
| `ai_models {provider}` | Lists the models a provider offers (live when askable, else defaults with `defaults: true`) |
| `ai_prompts_dir` | Prepares the user's prompts folder (creating it and writing the two example prompts once) and returns its path |
| `ai_list_prompts {screen, folder?, lang?, reply?}` | The prompts of a palette (`compose`, `compose-selection`, `mail`, `selection`, `attachment`: see "What the palette works on"), labels in `lang`, with `available`: whether this version can run them yet |
| `ai_run {prompt, variant?, draft_id, revision, selection?, lang}` | Starts a run and answers `{run_id, streamed}` at once |
| `ai_get_run {run_id}` | State, decision, error, and the proposal while it can be applied |
| `ai_apply {run_id, revision, choice?}` | Applies the proposal to the draft, if the draft is still at the revision the run read; answers the draft saved |
| `ai_dismiss {run_id}` | Turns the proposal down, or cancels a run still going |
| `ai_cancel {run_id}` | Stops a run: kills the CLI process group or closes the HTTP connection |
| `ai_suggestions {folder}` | Pending suggested targets for the conversations shown |
| `ai_dismiss_suggestion {run_id, thread}` | Sets one suggested target aside |

Events: `AiDelta {run_id, text}`, transient, the fragments of a text answer; `AiDone {run_id}`; `AiFailed {run_id, code, message, why}`, `code` `ai_cancelled` for a cancel, `why` the reason of the failure (`docs/contract.md`, "Errors"); `AiStatusChanged` when AI settings or keys change. Errors: `AI_DISABLED` (1017) when `ai.enabled` is off, `AI` (1018) with the AI error code in `data.code` and the reason of the failure in `data.reason` (`docs/contract.md`, "Errors"), `REVISION_CONFLICT` (1012) when the draft changed.

A run is checked before anything is written or sent: the AI on, the prompt known and wired, its variant, the draft's revision, some text of the user's. Then its row is written (`running`), the run waits for one of the `ai.max_parallel` places, the text comes as `AiDelta`, the answer is checked (`answer::read`) and kept as a proposal, in memory, for `ai_apply`. `ai_cancel` and the end of a run take it out of the running ones under one lock, so only one of them decides how it ended.

The user's prompts folder is read again when its files change (name, size, date), at the next use: no watch thread.

For tests, `NICEMAILER_FAKE_AI=<file.json>` makes the core answer from a table `{"<task>": "<answer>"}` instead of calling a provider. The answer `@each-thread <target>` suggests that target for each conversation of a batch, whose ids a test cannot know in advance.

## In the app

In a reply, **⌃I**, and elsewhere **`a`**, open the **AI palette**, as does a click on the AI block of the status bar (sparkles, with the key reminder `a` or `⌃I`; `docs/geek-ui.md`): a picker like the one of `f`, over the rest of the window, as the command palette of an editor. Its rows are the prompts of the screen. A prompt with variants is one row, "Translate…", "Rewrite…": choosing it shows its variants in the palette's place, under its name, and Escape comes back to the prompts (`InterfaceController.aiVariantsOf`). As soon as something is typed, the variants are rows too ("Rewrite · Shorter", "Translate · Into Japanese"), so that typing finds any of them at once; "not yet" marks a prompt this version cannot run. Typing filters and ranks the rows as in every picker (start of the label, words, initials), and a prompt's letters are its search words: `c` brings Proofread first, `rc` Rewrite · Shorter. The **first row is highlighted** and Return runs it: ⌃I then Return proofreads a reply, `a` then Return summarizes the mail, or sorts the Quarantine, ⌃I then Return on a passage selected gives its other wordings. So the palette lists the most used prompts first (`Catalog::menu`): by the screen's scopes (the sorting of the whole folder before the mail; the conversation before one of its mails), then in the order of the built-in prompts (`BUILTIN`, from the most useful), the user's after them. If the AI is off, the status bar says how to turn it on (`ai.enabled`).

### What the palette works on

The palette offers the prompts of its **target**, not of the window's layout (`InterfaceController.aiScreen`, `Screen` in `nm-ai`):

| Target | Screen | Prompts |
|---|---|---|
| The reply written (⌃I), nothing selected | `compose` | proofread, rewrite, translate into the language of the mail received (a reply only: the app passes `reply`), translate…, subjects… |
| A passage selected in the reply (⌃I) | `compose-selection` | other wordings, then proofread, improve, rewrite, translate of the passage |
| One mail: the one marked alone, else the one shown, else the row under the cursor | `mail` | summary, quick replies, translation, security check, dates, contact card |
| Several mails marked | `selection` | filing them (Suggest a folder; Sort the Quarantine there) |
| A file of the conversation shown, among the rows of one mail | `attachment` | a summary of the file |

A summary or a quick reply means nothing for several mails, and filing one mail alone is what the folder keys are for. One exception, from the prompt rather than the folder: a prompt of a set that takes the whole folder when nothing is marked (`unmarked = "folder"`, the sorting of the Quarantine) is offered on one mail too, first, since it still has its folder to work on. So in Quarantine the palette sorts first, and the security check of the mail shown is right there. A prompt over several mails other than filing (summarizing a few newsletters) would only need a `selection` prompt: the screens are ready for it.

Out of a reply, **`a`** opens the palette of one mail: summary, quick replies, translation into your language, security check, dates, contact card. When the conversation shown has files whose text the core can read, each gets a row of its own after the mail's prompts, with its icon: "Summarize · devis.pdf"; typing the file's name finds it (`AI.readableAttachments`: in the reader's order, a file attached again to a reply once, as `sa` saves it; a picture or an archive has no row). The panel's title names the file. The files of a row under the cursor whose conversation is not shown are not loaded, so they are not offered. A prompt of one mail works on the mail under the reader's cursor (`ctrl-j`, `ctrl-k`) when its conversation is shown, else on its latest mail received; a prompt of the conversation on all of it.

### A passage selected

In a reply, **select a passage, then ⌃I**: the palette is the passage's. **Other wordings** comes first, so ⌃I ↩ asks for other wordings of it: up to five synonyms when the passage is a word or a few words you hesitate over, three wordings when it is longer (one prompt: you do not choose between "a word" and "a passage" before asking); proofread, improve, rewrite and translate work on the passage alone. The core sends the passage, then the whole draft with the passage marked `<selected>…</selected>` (`draft.context`: your sentences around it and the mail replied to, quoted below; a long draft is cut around the passage). The panel lists the texts, numbered, **the first highlighted**: the prompts give the best first, so Return takes it (⌃I ↩ ↩); ↑ ↓ move the highlight to another (`AIRun.choice`), a number takes one directly; the core puts it in place of the passage, once sure the draft is still the one it read, and the cursor goes after it. ⌘Z gives the passage back. The passage is the one selected when ⌃I was pressed (`AppModel.aiPassage`), sent in UTF-16 units of the body as `selection`.

In **Quarantine**, the palette starts with **Sort the Quarantine**, so `a` then Return sorts the whole folder (the prompt's `unmarked = "folder"`), or the conversations marked. Nothing takes the keys meanwhile: the status bar says "20 of 47 sorted", and Escape stops it (what is sorted stays). As each batch ends, its rows show their target after an arrow ("→ Newsletter", cut to "→ Newsl…" in a narrow list such as two columns, where the subject needs the room: `AI.suggestionTag`), and the status bar gives the reason of the one under the cursor. **Return** on a row with a suggestion moves it there, as the target's key would; any move decides the suggestion (`accepted` or `other`). **With conversations marked, Return applies the suggestion of each of them**: ⌘A then Return applies the whole sorting at once, and unmarking a few first leaves them out (`AppModel.acceptSuggestions`). A marked row without a suggestion stays, still marked. As soon as rows with suggestions are marked, the status bar offers it, the key and the count first so that a narrow bar cuts only the details: "AI: ↩ applies 28 suggestions · Newsletter 28" (`AI.markedSuggestionsLine`). One `move_threads` per target, in the order of the list (`AI.suggestionGroups`), then one step of `z` holding every undo token: `z` puts the whole sorting back. The status bar counts them by folder, short so as not to be cut: "Applied: Newsletter 7 · Archive 4 · z: undo". A conversation whose sender may be spoofed is left by the core, as after a grouped move by a key: the first is asked about, and the status bar counts them ("10 to check (spoofing)"). Every target is applied, Inbox (the sender accepted) and Banned (the sender banned) included: the gesture is the user's, on rows they marked and saw, and `z` undoes the decisions too. Elsewhere, with several conversations marked, **Suggest a folder** files them (`unmarked = "cursor"`: it is offered only for a selection).

The result of a prompt **takes the place of the palette** it was chosen in, for a reply as for a mail: the same width, its top at the palette's top, growing downward as the answer streams in, so that the eyes stay where they already are (`InterfaceController.aiPlacement` says where the AI shows: `palette`, `panel`, `none`). The panel of a mail: a translation, a summary with its action items, a verdict (its risk in a colour, "Raised by NiceMailer" when the core raised it), or the quick replies, numbered, the first highlighted: Return (or a number) starts the reply to the mail with that text above the quotation, apart from what a reply already started holds by an empty line.

A prompt chosen, the text is saved first (the core reads the draft as saved, at its revision), the last keys typed included: the editor reports what is typed only after a pause, so the app asks it for its text first (`flush`, as sending does); an editor that does not answer runs nothing ("The text could not be read"). Meanwhile the **AI panel** opens in the palette's place, over the reply, its text still visible around it:

| While | Shows | Keys |
| --- | --- | --- |
| the run goes on | the text as it comes, without the segment tags | Escape stops it |
| a replacement is proposed | the differences, removed words struck out in the error colour, added ones underlined in the accent colour | Return or `y` accepts, Escape or `n` refuses |
| subjects are proposed | the numbered list, the first highlighted | Return takes the one highlighted, ↑ ↓ move it, a number chooses directly; Escape or `n` refuses |
| a mail's text, summary or verdict is shown | it | Escape or Return closes it |
| a mail's dates are proposed | one block per appointment, spaced out, the first highlighted: when (in words, in the app's language), what, where, how the date was read | Return saves the calendar file of the one highlighted, ⌘Return saves it and opens it (Calendar imports it), ↑ ↓ move, a number chooses directly; the panel stays open for another; Escape closes it |
| quick replies are proposed | the numbered list, the first highlighted | Return (the one highlighted, ↑ ↓ move it) or a number starts the reply with it; Escape or `n` refuses |
| the sender's card is proposed | one highlighted block, as a card of the address book: the name, the job and company, the addresses, the numbers with their label (Mobile, Work, Home, Fax, Phone), the postal address, the links; under it, in grey, what was left out ("Left out, not valid: …") | Return saves the `.vcf` to Downloads (never overwriting: "(2)"), ⌘Return saves it and opens it (Contacts asks before adding it); the panel closes; `c` copies the card as text, without what was left out; Escape closes it without saving |
| it failed | why, in the error colour | Escape or Return closes it |

Whatever the result, **`c`** copies its whole text to the clipboard, and the panel stays open (a proposal can still be accepted): a summary with its action items, a verdict with its reasons, a translation, a list with its numbers ("1. …"), the appointments one per line, and for a replacement the **new text** rather than its differences (the segments rewritten, a blank line apart). There is nothing to copy while the run goes on, after a failure, when no change is proposed or no date found; the hint under the title says `c copy` only where it works (`AI.copyText`). The status bar says "Result copied to the clipboard".

The panel takes every key while it is open: the text cannot change under a proposal, and a letter pressed only says which keys answer. Accepted, the text becomes the core's (`ai_apply`): the words changed go to the editor as one step of its undo (`replaceRange`, the cursor after them), so **⌘Z** gives the text back like any change typed. In a **formatted draft** ([editor.md](editor.md)) the AI keeps the formatting:

- **The whole text**: the core reads the HTML (`mail_html::ai_view`): each run of the user's top-level blocks (paragraphs, headings, lists) is a segment, sent as HTML after a note asking the model to answer in the same tags; the quotation, its introduction, a forward and the signature are found as in a text draft, on the text each block gives in the mail's text part. The answer is cleaned (`mail_html::ai_block`: the editor's tags only, plain text made paragraphs) and spliced in place of the blocks; the differences shown are those of the text. The editor takes the new HTML whole (`replaceContent`), one step of its undo.
- **A passage selected**: measured in the editor's text (a line per paragraph, heading or list item, `documentText`), the same text the core builds (`AiView::view`), and sent as text with that text as its context. The core cannot splice a text into HTML at a text offset without breaking its tags: `ai_apply` checks the draft is still at the revision read and gives the new text back (`text`); the editor puts it in place of the passage (`replaceRange`), with the formatting of the passage (a word in bold replaced stays in bold).

The rules are pure functions (`AI.swift`: the key answers, the hint, the cursor, the diff as text); the model calls the core (`AppModel+AI.swift`); the panel is `AIPanel` (`ComposerView.swift`). An AI event that comes before the answer of `ai_run` is kept and replayed once the run's id is known; the end of a run is taken even after a gap of events, and after missed events the app asks the core for the state of the run it waits for.

## From the terminal

```sh
nicemailer ai status [--check]          # on or off, provider, access, models, ready; --check tests the active provider
nicemailer ai provider set <provider> [--access cli|api] [--path …] [--url …] [--name …]   # "" for the default
nicemailer ai model set <fast|default|high> <model> [--provider …]                         # "" for the default
nicemailer ai models [<provider>]       # models offered by the provider, with chosen levels marked
nicemailer ai key set <provider>        # save the API key in the Keychain (read without echo, then tested if active)
nicemailer ai key remove <provider>     # remove the API key from the Keychain
nicemailer ai prompts list [--screen compose|compose-selection|mail|selection|attachment] [--folder quarantine] [--lang fr]
nicemailer ai prompts export [<id>…] [--dir …]   # copies of built-in prompts to start from; never overwrites
nicemailer ai prompts examples [--dir …]          # the two example prompts (accept, decline a request); never overwrites
nicemailer ai prompts check [<dir>]     # your prompt files checked without the core; status 1 if one is refused
nicemailer ai run <prompt> --draft <id> [--variant k] [--lang fr] [--apply] [--choice N]
```

`ai run` opens the draft as the app does, starts the prompt, shows the text as it comes, then the proposal: a replacement as a word diff in the `wdiff` style, `[-removed-]{+added+}`, or the numbered subjects. Nothing changes without `--apply` (and `--choice N` for a subject); without it, the proposal is dismissed. Ctrl-C stops following, not the run.

While a text answer comes, the tags of the segments are hidden (`nm_ai::message::SegmentFilter`, in the core, for every client): a tag may be cut between two fragments, so a `<` that may start one is held back until the next fragment tells, and the text outside the segments is not shown.

Tried on 14 November 2026 with Claude Code 2.1.325, Claude Pro, `claude-haiku-5-5`: a reply proofread and applied in 1.75 s, the start of the process included; the signature and the quotation untouched, `14h` kept.

## Tests

| Test | What it covers |
| --- | --- |
| `cargo test -p nm-ai` (unit, `src/`) | The safety check (every way an announcement can fail), the reading of the stream, the fake provider |
| `tests/fixtures.rs` | The recordings of the real binary (`tests/fixtures/claude-code/`, described in their README) show what they claim, and name no user or machine |
| `tests/claude_code.rs` | The provider against a fake `claude`, a shell script that replays the recordings turn by turn and keeps what it read: the order probe, interrupt, message; a process announcing tools gets the probe only; not signed in is found before the content is sent; the safety options are passed; a timeout and a cancel kill the process group, grandchildren included; a missing binary |
| `tests/catalog.rs` | Every built-in prompt loads without problem or warning, has English and French labels, and builds a system prompt for each variant; the menus of the spec; replacing, adding and disabling; a file refused alone; each rule refused with its line; keys shared across a screen; the hash, unchanged by comments, labels and key order, changed by the text, inputs, level or model; `level` read and refused when unknown |
| `nm-engine` (`tests/config.rs`, `config_write.rs`) | The `[ai]` table and the tables of the providers: defaults, routes, addresses, models by level, an API key refusing the file, the keys of before read with their warning; `set_ai` keeps the rest of the file, removes a value back to its default, refuses any other key and an invalid value, and replaces the keys of before |
| `nm-daemon` (`tests/ai_rpc.rs`) | `config_set_ai` and `ai_status` through the real core: the providers listed with their accesses, a route this version does not run refused before anything is written, an address in clear text warned about, `AiStatusChanged` after a change by a client and by hand; a run takes the model of its level, and is refused without one |
| `AISettingsTests` (Swift) | The AI tab against a fake core: what it reads, what it writes (once per value, empty for the default), a refused change, Test, the address in clear text, the sentence on the data, the reasons said in the user's language; a key sent then tested, refused, removed |
| `preferences-ai.uiscript`, `preferences-ai-key.uiscript` | The AI tab in the app, and its API key (`UITests/README.md`) |
| `nm-ai` (`api.rs`, `anthropic.rs`, `tests/anthropic.rs`) | The schema made strict, the HTTP errors as codes, a fenced JSON read; against a local fake server: the key in its header and never in the address nor in a `Debug` print, the body (stream, schema, no tool), the text as it comes, a structured answer whole, each refusal of the API, no server, a stream too slow timed out, a cancel closing the connection, the models listed |
| `nm-ai` (`chat_completions.rs`, `gemini.rs`, `ollama.rs`, `tests/http_routes.rs`) | The body of each API, the reading of each stream, the lists of models filtered; against a fake server: the key's header, never in the address, a compatible server without key and its second try without the schema, Gemini's 400 for a bad key and its model in the path, Ollama's context, a text too long refused before sending, a model not installed, Ollama not running |
| `nm-engine` (`tests/keychain.rs`) | An API key on a throwaway Keychain file: saved per provider, read back, its hint read without it, replaced, removed, shown in Keychain Access by its label and hint, never its value |
| `nm-daemon` (`tests/ai_rpc.rs`, `claude_by_an_api_key_runs_through_the_core`) | `anthropic-api` through the real core and a fake server: refused without a key before anything is sent, tested by the models once a key is saved, a run streamed and recorded as billed, `ai_models` read from the provider or by default |
| `nm-daemon` (`tests/ai_rpc.rs`, `ollama_runs_through_the_core_at_its_address`, `mistral_runs_through_the_core_with_its_key`) | Ollama at the address of its settings, tested by its version and its models, a run with its context, billed 0; Mistral with its key, a model by default it does not offer said by the test, a run billed |
| `nm-daemon` (`tests/ai_rpc.rs`, `an_api_key_is_saved_and_never_given_back`) | `set_ai_key` through the real core: the key never in an answer, its hint, replaced, removed; refused when not a key, for Ollama, for an unknown provider, and to an agent |
| `nm-ai` (unit, `diff.rs`) | The word diff: order removed-then-added, both texts rebuilt, spacing alone not a change, no glued words, huge texts replaced whole |
| `nm-core` (unit, `segments.rs`) | Replies, answers between quoted lines, signatures, forwards in English and French, Windows line ends; unchanged segments give the body back byte for byte, also on 3,000 random bodies made of every kind of line, none of whose segments holds a quoted line, a signature or a forwarded mail |
| `nm-ai` (unit, `message.rs`) | The segments sent and read back; the tags hidden from the streamed text however the answer is cut, from 1 byte to whole; a `<` of the text kept; text outside the segments not shown |
| `nm-cli` (unit, `ai.rs`) | The word diff as text, the export that keeps existing files and writes files that load as the built-in prompts, the status and the menu as text |
| `tests/answer.rs` | Each output, accepted and refused, case by case; the recorded answers of phase 0 read; the floor of the verdict |
| `nm-store`, `tests/ai_runs.rs` | A run from start to decision; ending and deciding once; failed and cancelled runs keep their raw answer; runs left running fail at start; the purge keeps everything but the texts and leaves running runs alone; suggestions follow their run and their conversation, and a batch is written whole or not at all |
| `nm-daemon`, `tests/ai_rpc.rs` | The real core: a conversation summarized (the mails in order, the quote of a reply left out, the user marked, the app's language), a mail translated (the latest received, into the app's language, no variant), a reply translated into the language of the mail received (listed on a reply before the list of languages, the mail replied to sent), no prompt of a reply on a new mail (left out of the list, refused to run with nothing sent), a quick reply chosen and given back, a low verdict raised by a link that lies, and by a Reply-To on another domain alone (given by `get_thread`, shown to the model; one of the same organization raising nothing), a mail prompt without its conversation; a reply proofread from the menu to the saved draft, quotation untouched; nothing runs while the AI is off; what cannot work refused before any row is written; an answer with the wrong segments fails and is kept; a draft changed during the run is not overwritten; a subject chosen; a run cancelled and its `claude` process killed; a `claude` that announces tools never gets the mail |
| `nm-daemon`, `tests/ai_rpc.rs`, sorting | On a mailbox of the generator: the whole Quarantine sorted in one batch (the events in order, the suggestions by conversation, a move to the target suggested accepting it, one elsewhere not, one set aside); batches of two, the bad ones not sinking the good one, the progress to the end; a run whose every batch fails; a prompt outside its folder, nothing to sort |
| `nm-store` (unit, `attachment_text.rs`) | The kind by MIME type then by name; text in UTF-8, Windows-1252 and UTF-16; HTML as the reader; a DOCX's paragraphs, tabs and breaks, tab stops, deleted text and field codes left out; a PDF's text; an attached mail's headers and text; the text tidied, blank files refused, long ones cut, big ones not read; damaged DOCX, Word files locked by a password and damaged PDFs refused with a reason |
| `nm-daemon` (unit, `extract.rs`) | The child's answer read back (text, locked, damaged); a reader that crashes fails the reading only; one that hangs is killed at the delay and gone afterwards; text and HTML read in the core; a file too large not read |
| `nm-daemon`, `tests/ai_rpc.rs`, writing and attachments | A reply written from notes: the notes as the segment, the mail replied to, the user as the draft's From told not to sign twice, the language rule; applied, signature and quotation untouched; a new mail written from notes without a mail replied to. A PDF attached read in its own process and summarized (`readable` in `get_thread`, the message in the history); a picture refused at once, an unknown attachment, none given; a damaged PDF failing the run once read, nothing sent, the core still answering |
| `nm-daemon` (unit, `ai.rs`) | The hosts of URLs and link texts ("Cliquez ici" names no site), the findings: authentication, a link that lies, a bare IP, the same organization under another name not flagged; a Reply-To on another domain, or another mailbox of a public provider, and not a subdomain of the sender's organization nor the From itself |
| Swift, `AITests.swift` | The screen of the palette by its target (the reply, one mail, several marked) and the conversation of a mail's prompt, the status bar of a sorting and of a suggestion; the keys of the panel in each phase (a mail's proposals only read, its quick replies chosen), a result as text, a quick reply put above the quotation, the hint, the diff as text, the cursor after a replacement, the proposals decoded, the errors said; through the keys against `FakeCore`: ⌃I and the menu (a prompt not available yet, the variants), a proofreading saved, run, streamed, accepted and undone, Escape stopping a run and refusing a proposal, a failure, a subject chosen, an end that comes before the run's id or after a gap, the AI off; `a` with a mail shown (the reading menu, a summary that takes the keys until closed, the mail under the cursor for a translation, a quick reply starting the reply), `a` on the list alone summarizing the row under the cursor, filing with several marked; the files the AI reads, once each with their mail, as rows of the mail's palette after its prompts, none asked for without them, the one chosen run with its `attachment_id` and named in the panel's title; the Quarantine sorted in two columns, the rows showing their target, Return moving one there; Return on marked rows applying each suggestion, one request per target in the order of the list, the rows without one staying marked, one `z` for all, the status bar counting by folder and the suspects (`returnOnMarkedRowsAppliesEachSuggestion`, `theSuggestionsAreGroupedByTargetInTheOrderOfTheList`) |
| `UITests/ai.uiscript` | The app with a real core answering from `fixtures/ai.ai.json` (`@each-thread <target>` answers a sorting for whatever conversations a batch holds): the menu (not typed), a mail written from the notes and refused, the differences, a letter not typed, applied with the quotation untouched and the cursor after the words, ⌘Z, a variant refused, a subject chosen; `a` with a mail shown: a summary (the keys not reaching the list meanwhile), a quick reply starting the reply apart from the words already typed; `a` on the list alone, a sorting in the background with the keys free (its progress, its suggestions reloaded, Escape stopping it), a suggestion shown and Return moving there; ⌘A then Return applying every suggestion of the Quarantine, the suspects of spoofing left and counted, one `z` putting the 28 back |
| `tests/real_claude.rs` | Ignored by default. The real binary, with the user's subscription: status, a prompt injection that must run nothing, a structured answer. Run it after an update of Claude Code: `cargo test -p nm-ai --test real_claude -- --ignored` |
| `UITests/aiattachment.uiscript` | A mail with a PDF, a DOCX, a damaged PDF and a picture (`fixtures/aiattachment.mbox`): `a` offers a row per readable file after the mail's prompts, none for the picture; the PDF's row found by its name, read by a real core in its own process, summarized, copied with `c`; the DOCX; the damaged PDF failing with its name and reason |
