// The space between pasted paragraphs, kept as empty lines
// (`specifications/edition.md`, "9. Collage").
//
// In the editor a paragraph is one line and has no margin, as in Apple
// Mail; a blank line is an empty paragraph (`editor.css`, and the core's
// `mail_html::tag_style`, which writes `margin: 0` on every `<p>` sent).
// An HTML written elsewhere does not follow that model: a browser draws
// each `<p>` with a margin of 1em above and below, and a page may set its
// own (`p { margin-top: 2em }` in a `<style>` block). The schema keeps no
// margin, so without this step the paragraphs of a paste would end up
// glued together.
//
// Before the schema reads the pasted HTML, an empty paragraph is put
// between two blocks that a browser would draw apart, when one of them is
// a paragraph. Only "is there a space?" is answered, not "how much?": an
// empty line (about 1.45em) stands for any margin, 1em or 2em alike.
// Reading the exact size would only choose between one and two empty
// lines, for a lot more code.
//
// The margins are read from the HTML itself: the browser's defaults, then
// the rules of its `<style>` blocks, then the `style` attribute of each
// tag. This is a small cascade, not a browser's: no inheritance, no
// `@media`, no margin collapsing through a parent. It is enough for what
// is pasted in practice: generated HTML (`p { … }`), Cocoa's HTML (Pages,
// TextEdit: `p.p1 { margin: 0 … }`, so no empty line is added), Obsidian
// and pages copied from a browser.

/** The blocks whose margins are weighed. Headings are left out: the
 * editor gives them a margin of its own, and an empty line next to one
 * would double it. */
const BLOCKS = new Set(['p', 'div', 'ul', 'ol', 'blockquote', 'pre'])

/** A ProseMirror copy carries this attribute: a paste from the editor
 * itself, whose paragraphs already have their empty lines. */
const OWN_COPY = 'data-pm-slice'

/** One declaration of a margin, and what decides whether it wins. */
interface Decl {
  value: string
  /** `[important, inline, ids, classes, types, order]`, compared in turn. */
  rank: number[]
}

/** A rule of a `<style>` block reduced to the margins it sets. */
interface Rule {
  selector: string
  specificity: [number, number, number]
  /** `margin-top` and `margin-bottom`, with their `!important`. */
  decls: { property: 'top' | 'bottom'; value: string; important: boolean }[]
}

/**
 * The pasted HTML with an empty paragraph between two blocks drawn apart
 * by their margins; `html` unchanged when nothing is to be added.
 */
export function spacePastedParagraphs(html: string): string {
  if (html.includes(OWN_COPY)) return html
  const doc = new DOMParser().parseFromString(html, 'text/html')
  const rules = styleRules(doc)
  let added = false
  // TypeScript note: `querySelectorAll` gives a static list, so inserting
  // nodes while walking it neither skips nor revisits an element.
  for (const first of Array.from(doc.body.querySelectorAll('*'))) {
    const second = nextBlock(first)
    if (!second || !isBlock(first)) continue
    if (first.localName !== 'p' && second.localName !== 'p') continue
    if (isBlank(first) || isBlank(second)) continue
    // Adjacent vertical margins collapse: the space between two blocks is
    // the larger of the two, not their sum.
    const gap = Math.max(length(margin(first, 'bottom', rules)), length(margin(second, 'top', rules)))
    if (gap <= 0) continue
    const empty = doc.createElement('p')
    empty.appendChild(doc.createElement('br'))
    first.after(empty)
    added = true
  }
  if (!added) return html
  // The `<style>` blocks and the `<head>` are left behind: the schema
  // drops them anyway.
  return doc.body.innerHTML
}

function isBlock(el: Element): boolean {
  return BLOCKS.has(el.localName)
}

/** The block that directly follows `el`, with only white space between. */
function nextBlock(el: Element): Element | null {
  for (let node = el.nextSibling; node; node = node.nextSibling) {
    if (node.nodeType === node.COMMENT_NODE) continue
    if (node.nodeType === node.TEXT_NODE) {
      if (node.textContent?.trim()) return null
      continue
    }
    const next = node as Element
    return isBlock(next) ? next : null
  }
  return null
}

/** An empty block (`<p><br></p>`, `<div><br></div>`) is already a blank
 * line: none is added next to it. */
function isBlank(el: Element): boolean {
  return !el.textContent?.trim() && !el.querySelector('img')
}

/** The margins a browser gives each block before any CSS of the page. A
 * list inside a list item has none. */
function defaultMargin(el: Element): string {
  switch (el.localName) {
    case 'p':
    case 'blockquote':
    case 'pre':
      return '1em'
    case 'ul':
    case 'ol':
      return el.parentElement?.closest('li') ? '0' : '1em'
    default:
      return '0'
  }
}

/** The margin of `el` on one `side`, as the cascade decides it. */
function margin(el: Element, side: 'top' | 'bottom', rules: Rule[]): string {
  let best: Decl = { value: defaultMargin(el), rank: [-1] }
  const consider = (decl: Decl) => {
    if (compare(decl.rank, best.rank) >= 0) best = decl
  }
  rules.forEach((rule, order) => {
    if (!matches(el, rule.selector)) return
    for (const d of rule.decls) {
      if (d.property === side) consider({ value: d.value, rank: [d.important ? 1 : 0, 0, ...rule.specificity, order] })
    }
  })
  for (const d of declarations(el.getAttribute('style') ?? '')) {
    if (d.property === side) consider({ value: d.value, rank: [d.important ? 1 : 0, 1, 0, 0, 0, 0] })
  }
  return best.value
}

function compare(a: number[], b: number[]): number {
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const d = (a[i] ?? 0) - (b[i] ?? 0)
    if (d !== 0) return d
  }
  return 0
}

/** `el.matches`, false for a selector this engine does not understand
 * (`p::first-line`, a selector of Word's). */
function matches(el: Element, selector: string): boolean {
  try {
    return el.matches(selector)
  } catch {
    return false
  }
}

/**
 * A length as a number, only its sign mattering: `0`, `0.0px`, `auto`, a
 * negative margin and anything unreadable are no space.
 */
function length(value: string): number {
  const n = Number.parseFloat(value)
  return Number.isFinite(n) && n > 0 ? n : 0
}

/** The rules of every `<style>` block that set a vertical margin. */
function styleRules(doc: Document): Rule[] {
  const rules: Rule[] = []
  for (const style of Array.from(doc.querySelectorAll('style'))) {
    for (const { selectors, body } of cssRules(style.textContent ?? '')) {
      const decls = declarations(body)
      if (decls.length === 0) continue
      for (const selector of selectors.split(',').map(s => s.trim()).filter(Boolean)) {
        rules.push({ selector, specificity: specificity(selector), decls })
      }
    }
  }
  return rules
}

/**
 * The plain rules of a style sheet, `selectors { body }`. A rule starting
 * with `@` (`@media`, `@font-face`) is skipped with all it holds: a rule
 * for small screens is not what the page looks like where it was copied.
 */
function cssRules(css: string): { selectors: string; body: string }[] {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, '').replace(/<!--|-->/g, '')
  const out: { selectors: string; body: string }[] = []
  let i = 0
  while (i < text.length) {
    const open = text.indexOf('{', i)
    if (open < 0) break
    const head = text.slice(i, open).trim()
    // Find the brace that closes this one, past any nested block.
    let depth = 1
    let j = open + 1
    while (j < text.length && depth > 0) {
      if (text[j] === '{') depth++
      else if (text[j] === '}') depth--
      j++
    }
    if (!head.startsWith('@')) out.push({ selectors: head, body: text.slice(open + 1, j - 1) })
    i = j
  }
  return out
}

/** The vertical margins a list of declarations sets, in order. */
function declarations(body: string): Rule['decls'] {
  const out: Rule['decls'] = []
  for (const part of body.split(';')) {
    const colon = part.indexOf(':')
    if (colon < 0) continue
    const name = part.slice(0, colon).trim().toLowerCase()
    let value = part.slice(colon + 1).trim()
    const important = /!\s*important$/i.test(value)
    if (important) value = value.replace(/!\s*important$/i, '').trim()
    switch (name) {
      case 'margin': {
        // One to four values: top, right, bottom, left; a missing bottom
        // is the top.
        const values = value.split(/\s+/)
        out.push({ property: 'top', value: values[0] ?? '0', important })
        out.push({ property: 'bottom', value: values[2] ?? values[0] ?? '0', important })
        break
      }
      case 'margin-top':
      case 'margin-block-start':
        out.push({ property: 'top', value, important })
        break
      case 'margin-bottom':
      case 'margin-block-end':
        out.push({ property: 'bottom', value, important })
        break
    }
  }
  return out
}

/** The specificity of a selector: ids, then classes, attributes and
 * pseudo-classes, then tag names. Close enough for the selectors of a
 * mail; `:not(…)` and the like are counted roughly. */
function specificity(selector: string): [number, number, number] {
  const ids = selector.match(/#[\w-]+/g)?.length ?? 0
  const classes = selector.match(/\.[\w-]+|\[[^\]]*\]|(?<!:):(?!:)[\w-]+/g)?.length ?? 0
  const types = selector
    .replace(/#[\w-]+|\.[\w-]+|\[[^\]]*\]|::?[\w-]+(\([^)]*\))?/g, ' ')
    .split(/[\s>+~]+/)
    .filter(t => /^[a-z][\w-]*$/i.test(t)).length
  return [ids, classes, types]
}
