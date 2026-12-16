import Foundation
import WebKit

/// The "paper" of an HTML mail, made transparent so that the theme's
/// background shows through (`docs/thread-display.md`, "HTML of the sender").
///
/// Most newsletters paint their page: white cards on a pale grey or cream
/// sheet. On a theme's palette (a sepia or a blue-tinted background), these
/// sheets look like a foreign block. Removing **every** background would be
/// simpler and wrong: the white text of a dark banner or of a button would
/// become unreadable. So only a background that plays the part of paper goes:
///
/// - **pale and almost grey** (`isPaper`), since its text is then dark and
///   stays readable on the theme's light background, or on its dark one once
///   Dark Reader made that text light. For a mail shown with its own dark
///   mode, paper is the opposite: dark and almost grey;
/// - **not made transparent inside a background that is kept** (a white card
///   in a green banner, a white block that leaves only a stripe of an orange
///   table visible, a white label that hides the line drawn behind it): its
///   dark text would end up on the green. It is **painted with the theme's
///   background** instead (`inside`): the pane is of that one plain colour,
///   so it looks transparent and still hides what is under it;
/// - **not a control or a highlight**: links, buttons and inline text keep
///   their background, which gives them their shape;
/// - **not a line**: a pale grey row of 1 px on white is a separator.
///
/// An element with an image (`url()`) keeps its background, as its text was
/// chosen for the image; a card in it is painted as in a banner.
///
/// Why a script, when the core could edit the CSS: which background an
/// element really has depends on the cascade (`bgcolor`, `style`, the sheets
/// of the mail, `@media`), which only WebKit knows. The script runs in a
/// content world of its own, as `MailFrame.fitUserScript`; the mail's own
/// JavaScript stays off.
enum MailBackground {
    /// Largest difference between the red, green and blue of a paper colour
    /// (0 to 255): cream (`#FAF8F5`) passes, a frank yellow does not.
    static let maxTint = 40
    /// Smallest luma of a light paper (`#D8D8D8` and above).
    static let lightLuma = 215.0
    /// Largest luma of the paper of a dark mode.
    static let darkLuma = 50.0
    /// An element this thin, in CSS pixels, is a line, not a surface.
    static let lineThickness = 4
    /// An empty element no larger than this, in CSS pixels, inside a
    /// background that is kept, is a shape (a dot, a bullet), not a sheet.
    static let shapeSize = 40

    /// The custom property of the page that holds the theme's background,
    /// read by the script.
    static let pageColour = "--nm-page"
    /// The custom property of the page that says when the sheets go
    /// (`reader.transparent_background`), read by the script.
    static let whenProperty = "--nm-transparent"

    /// When the sheets of the mails go (`reader.transparent_background`).
    ///
    /// Swift note: a `String`-backed enum turns the theme's word into a
    /// closed set: `init(rawValue:)` gives nil for anything else, which
    /// `of` turns into the default rather than a crash.
    enum When: String {
        /// In both appearances: the sheet takes the palette's background.
        case always
        /// In the dark appearance only, where Dark Reader would paint the
        /// sheet a dark of its own, not the palette's; in the light one the
        /// mail keeps its white page, as the sender drew it.
        case darkOnly = "dark_only"
        /// Never: every mail keeps its sheet (Dark Reader's colours in the
        /// dark).
        case never

        static func of(_ word: String) -> When { When(rawValue: word) ?? .always }

        /// Whether the sheets go in this appearance. The script applies the
        /// same rule, at each change of appearance.
        func clears(dark: Bool) -> Bool {
            switch self {
            case .always: true
            case .darkOnly: dark
            case .never: false
            }
        }
    }

    /// The page's rules that give the script the theme's background, one
    /// per appearance, and when to use it. Only `#rrggbb`: a colour with
    /// transparency would let what is under a card show.
    ///
    /// In the page rather than in the script: the page changes with the
    /// theme, so the reader loads it again when only this key changes, and
    /// the script reads it at each pass, as it reads the colour.
    static func pageStyle(light: String, dark: String, when: When = .always) -> String {
        """
        :root { \(pageColour): \(light.prefix(7)); \(whenProperty): \(when.rawValue); }
        @media (prefers-color-scheme: dark) { :root { \(pageColour): \(dark.prefix(7)); } }
        """
    }

    /// Perceived lightness of a colour, 0 (black) to 255 (white), with the
    /// weights of Rec. 709.
    static func luma(_ r: Double, _ g: Double, _ b: Double) -> Double {
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// Whether a colour (0 to 255 each) is the paper of a mail. `dark`: of a
    /// mail shown with its own dark mode. The script applies the same rule.
    static func isPaper(_ r: Double, _ g: Double, _ b: Double, dark: Bool = false) -> Bool {
        guard max(r, g, b) - min(r, g, b) <= Double(maxTint) else { return false }
        return dark ? luma(r, g, b) <= darkLuma : luma(r, g, b) >= lightLuma
    }

    /// The world the script runs in, isolated from the page.
    @MainActor static let world = WKContentWorld.world(name: "NiceMailer-MailBackground")

    /// At the end of the document, before the page is first shown in most
    /// cases: no flash of the mail's own sheet.
    @MainActor static func userScript() -> WKUserScript {
        WKUserScript(source: script, injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: world)
    }

    /// The walk over each message, from its frame down.
    ///
    /// - It reads the colours the mail **wrote**: Dark Reader's sheets are
    ///   switched off while reading, and on again before WebKit draws
    ///   anything (the script never yields in between). The result does not
    ///   depend on how far Dark Reader got.
    /// - All reads come before all writes: alternating them would make
    ///   WebKit compute the styles of the page again for each element.
    /// - A cleared element gets an inline `!important` style, the one level
    ///   of the cascade a mail cannot beat, and its former value is kept, to
    ///   be put back when the appearance changes (light to dark and back).
    /// - The frame itself (the mail's `html`) is cleared by a class: inside
    ///   a shadow root, an `!important` rule on `:host` beats even the inline
    ///   style of the host (`MailFrame.baseStyle`).
    private static let script = """
        (() => {
          const MAX_TINT = \(maxTint), LIGHT = \(lightLuma), DARK = \(darkLuma), LINE = \(lineThickness),
            SHAPE = \(shapeSize);
          // The theme's background, read at each pass: it follows the appearance.
          let page = '';
          // When the sheets go (`When`), read at each pass with the colour.
          let when = 'always';
          const media = matchMedia('(prefers-color-scheme: dark)');
          const clears = () => when === 'always' || (when === 'dark_only' && media.matches);
          const luma = c => 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
          const isPaper = (c, dark) => Math.max(...c) - Math.min(...c) <= MAX_TINT
            && (dark ? luma(c) <= DARK : luma(c) >= LIGHT);
          // What each element had before, per message: [element, property, value, priority].
          const saved = new Map();

          // "rgb(r, g, b)" or "rgba(r, g, b, a)" as [r, g, b, a]; null for
          // another colour space, which is then left alone.
          function parse(text) {
            const m = text.match(/^rgba?\\(([^)]+)\\)$/);
            if (!m) return null;
            const n = m[1].split(/[\\s,\\/]+/).map(Number);
            if (n.length < 3 || n.some(Number.isNaN)) return null;
            return [n[0], n[1], n[2], n.length > 3 ? n[3] : 1];
          }
          const over = (c, below) => [0, 1, 2].map(i => c[i] * c[3] + below[i] * (1 - c[3]));

          // A gradient of paper colours only: newsletters write
          // `linear-gradient(#fdfdfd, #fdfdfd)` to stay white in the dark
          // mode of some mail apps.
          function isPaperImage(image, below, dark) {
            if (!/^(repeating-)?(linear|radial)-gradient\\(/.test(image) || /url\\(|image/.test(image)) return false;
            const colours = image.match(/rgba?\\([^)]+\\)/g) || [];
            return colours.length > 0 && colours.every(t => { const c = parse(t); return c && isPaper(over(c, below), dark); });
          }

          function restore(host) {
            host.classList.remove('nm-clear');
            for (const [el, property, value, priority] of saved.get(host) || []) {
              if (value) el.style.setProperty(property, value, priority);
              else el.style.removeProperty(property);
            }
            saved.delete(host);
          }

          // One element: 'none' (paints nothing), 'paper' (with the colour
          // it shows) or 'kept'.
          function judge(el, cs, below, dark) {
            const colour = parse(cs.backgroundColor);
            const image = cs.backgroundImage;
            if (!colour) return { kind: 'kept' };
            if (colour[3] === 0 && image === 'none') return { kind: 'none' };
            const shown = over(colour, below);
            if (image !== 'none' && !isPaperImage(image, shown, dark)) return { kind: 'kept' };
            if (colour[3] > 0 && !isPaper(shown, dark)) return { kind: 'kept', solid: image === 'none' };
            if (cs.display === 'inline' || el.matches('a, button, input, select, textarea')) return { kind: 'kept' };
            const contrast = dark ? luma(shown) - luma(below) : luma(below) - luma(shown);
            if (contrast > 4) {
              const r = el.getBoundingClientRect();
              // 0 x 0: not laid out (a folded message), nothing to measure.
              if (isLine(r)) return { kind: 'kept' };
            }
            return { kind: 'paper', shown };
          }

          const isLine = r => (r.height > 0 && r.height <= LINE) || (r.width > 0 && r.width <= LINE);
          // An empty dot or bullet: its colour is the drawing.
          const isShape = (el, r) => r.width > 0 && r.width <= SHAPE && r.height <= SHAPE
            && !el.textContent.trim() && !el.querySelector('img');

          // What a kept background holds. A link or a button is one drawing
          // with its content: left alone.
          function insideAll(el, dark, writes) {
            if (!page || el.matches('a, button, input, select, textarea')) return;
            for (const child of el.children) inside(child, dark, writes);
          }

          // An element over a kept background: its paper takes the theme's
          // colour, opaque, so that what is under it stays hidden. Only an
          // opaque paper: a veil over a picture is meant to show it.
          function inside(el, dark, writes) {
            const cs = getComputedStyle(el);
            if (cs.display === 'none') return;
            const colour = parse(cs.backgroundColor);
            const image = cs.backgroundImage;
            const shown = colour && colour[3] === 1 ? colour.slice(0, 3) : null;
            if (shown && isPaper(shown, dark) && (image === 'none' || isPaperImage(image, shown, dark))
                && cs.display !== 'inline' && !el.matches('a, button, input, select, textarea')) {
              const r = el.getBoundingClientRect();
              if (!isLine(r) && !isShape(el, r)) {
                writes.push([el, 'background-color', page, 'important']);
                if (image !== 'none') writes.push([el, 'background-image', 'none', 'important']);
                // From here the theme's colour is under everything: a sheet
                // in the card can be transparent as anywhere else.
                for (const child of el.children) walk(child, shown, dark, writes);
                return;
              }
            }
            insideAll(el, dark, writes);
          }

          function walk(el, below, dark, writes) {
            const cs = getComputedStyle(el);
            if (cs.display === 'none') return;
            const verdict = judge(el, cs, below, dark);
            if (verdict.kind === 'kept') {
              // A dark row whose gutters (cells) are paper: the colour of a
              // row is painted by its cells, so it moves to those that have
              // none, and the gutters become transparent, not dark.
              const cells = el.localName === 'tr' && verdict.solid ? [...el.children] : [];
              const judged = cells.map(c => [c, judge(c, getComputedStyle(c), below, dark)]);
              if (!judged.some(([, v]) => v.kind === 'paper')) {
                insideAll(el, dark, writes);
                return;
              }
              writes.push([el, 'background-color', 'transparent', 'important']);
              for (const [cell, v] of judged) {
                // Not `!important`: Dark Reader must still adapt it.
                if (v.kind === 'none') writes.push([cell, 'background-color', cs.backgroundColor, '']);
                if (v.kind === 'paper') walk(cell, below, dark, writes);
                else insideAll(cell, dark, writes);
              }
              return;
            }
            if (verdict.kind === 'paper') {
              writes.push([el, 'background-color', 'transparent', 'important']);
              if (cs.backgroundImage !== 'none') writes.push([el, 'background-image', 'none', 'important']);
              below = verdict.shown;
            }
            for (const child of el.children) walk(child, below, dark, writes);
          }

          function clear(host) {
            const root = host.shadowRoot;
            const body = root && root.querySelector('.nm-body');
            // `.paper`: a white sheet on purpose (Dark Reader is missing).
            if (!body || host.classList.contains('paper')) return;
            // What an earlier pass changed goes first: switched to the
            // light appearance with `dark_only`, the mail gets its sheet
            // back.
            restore(host);
            if (!clears()) return;
            const dark = media.matches && host.classList.contains('nm-own');
            const writes = [];
            let clearHost = false;
            const sheets = [...root.querySelectorAll('style.darkreader')]
              .map(s => s.sheet).filter(s => s && !s.disabled);
            for (const s of sheets) s.disabled = true;
            try {
              let below = dark ? [0, 0, 0] : [255, 255, 255];
              const frame = judge(host, getComputedStyle(host), below, dark);
              if (frame.kind === 'kept') {
                inside(body, dark, writes);
              } else {
                if (frame.kind === 'paper') { clearHost = true; below = frame.shown; }
                walk(body, below, dark, writes);
              }
            } finally {
              for (const s of sheets) s.disabled = false;
            }
            if (clearHost) host.classList.add('nm-clear');
            saved.set(host, writes.map(([el, property]) =>
              [el, property, el.style.getPropertyValue(property), el.style.getPropertyPriority(property)]));
            for (const [el, property, value, priority] of writes) el.style.setProperty(property, value, priority);
          }

          const hosts = [...document.querySelectorAll('.nm-msg')];
          const clearAll = () => {
            const root = getComputedStyle(document.documentElement);
            page = root.getPropertyValue('\(pageColour)').trim();
            when = root.getPropertyValue('\(whenProperty)').trim() || 'always';
            hosts.forEach(clear);
          };
          clearAll();
          media.addEventListener('change', clearAll);
          // A message unfolded: its lines can be measured now.
          for (const d of document.querySelectorAll('details')) {
            d.addEventListener('toggle', () => { if (d.open) d.querySelectorAll('.nm-msg').forEach(clear); });
          }
        })();
        """
}
