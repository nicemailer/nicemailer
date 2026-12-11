import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { spacePastedParagraphs } from '../src/pasteSpacing'
import { open } from './helpers'

const fixture = (name: string) => readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'fixtures', name), 'utf8')

/** The HTML after `html` is pasted into an empty editor of `mode`. */
function pasted(html: string, mode: 'html' | 'text' = 'html'): string {
  const { editor } = open(mode, '')
  editor.current!.view.pasteHTML(html)
  return editor.content()
}

const css = (rules: string, body: string) => `<html><head><style>${rules}</style></head><body>${body}</body></html>`

describe('the space between pasted paragraphs', () => {
  it('becomes an empty line, as set by a style block', () => {
    expect(pasted(fixture('generated.html'))).toBe(
      '<p>Bonjour Camille,</p><p></p><p>Voici le compte rendu de la réunion de mardi.</p><p></p>' +
        '<ul><li><p>budget validé</p></li><li><p>prochaine étape en janvier</p></li></ul><p></p>' +
        '<p>Bonne journée,<br>Dominique</p>',
    )
  })

  it("is the browser's margin when the page sets none", () => {
    expect(pasted('<p>one</p><p>two</p>')).toBe('<p>one</p><p></p><p>two</p>')
    expect(pasted('<p>one</p>\n  <p>two</p>')).toBe('<p>one</p><p></p><p>two</p>')
  })

  it('is one empty line, whatever the size of the margin', () => {
    expect(pasted(css('p { margin: 3em 0 }', '<p>one</p><p>two</p>'))).toBe('<p>one</p><p></p><p>two</p>')
  })

  it('is none when the margins are zero', () => {
    expect(pasted(css('p { margin: 0 }', '<p>one</p><p>two</p>'))).toBe('<p>one</p><p>two</p>')
    expect(pasted('<p style="margin: 0px">one</p><p style="margin: 0.0px 0 0 0">two</p>')).toBe('<p>one</p><p>two</p>')
    expect(pasted(css('p { margin-top: 0; margin-bottom: auto }', '<p>one</p><p>two</p>'))).toBe('<p>one</p><p>two</p>')
  })

  it('collapses the two margins, the larger one counting', () => {
    // Only the top margin of the second: still a space.
    expect(pasted(css('p { margin: 0 } p.b { margin-top: 1em }', '<p>one</p><p class="b">two</p>'))).toBe('<p>one</p><p></p><p>two</p>')
    // Only the bottom margin of the first.
    expect(pasted(css('p { margin: 0 }', '<p style="margin-bottom: 8px">one</p><p>two</p>'))).toBe('<p>one</p><p></p><p>two</p>')
  })

  it('follows the cascade: specificity, order, the style attribute, !important', () => {
    // A class beats a tag name, whatever their order.
    expect(pasted(css('p.x { margin: 0 } p { margin: 1em }', '<p class="x">one</p><p class="x">two</p>'))).toBe('<p>one</p><p>two</p>')
    // The same specificity: the last rule wins.
    expect(pasted(css('p { margin: 0 } p { margin: 1em }', '<p>one</p><p>two</p>'))).toBe('<p>one</p><p></p><p>two</p>')
    // The style attribute beats the style block…
    expect(pasted(css('p { margin: 1em }', '<p style="margin: 0">one</p><p style="margin: 0">two</p>'))).toBe('<p>one</p><p>two</p>')
    // …unless the block says !important.
    expect(pasted(css('p { margin: 1em !important }', '<p style="margin: 0">one</p><p style="margin: 0">two</p>'))).toBe(
      '<p>one</p><p></p><p>two</p>',
    )
  })

  it('ignores the rules of @media and the selectors it cannot read', () => {
    expect(pasted(css('p { margin: 0 } @media screen { p { margin: 2em } } p::first-line { margin: 2em }', '<p>one</p><p>two</p>'))).toBe(
      '<p>one</p><p>two</p>',
    )
  })

  it('keeps the Cocoa HTML of Pages as it was: its paragraphs have no margin', () => {
    expect(pasted(fixture('pages.html'))).toContain('<p>Ligne une</p><p></p><p>')
    expect(pasted(fixture('pages.html'))).not.toContain('<p></p><p></p>')
  })

  it('adds no line next to an empty paragraph, a heading, or between two divs', () => {
    expect(pasted('<p>one</p><p><br></p><p>two</p>')).toBe('<p>one</p><p></p><p>two</p>')
    expect(pasted('<h2>Title</h2><p>text</p>')).toBe('<h2>Title</h2><p>text</p>')
    // Apple Notes: a div per line, no margin.
    expect(pasted(fixture('notes.html'))).toContain('<p><strong>Courses</strong></p><ul>')
  })

  it('separates a paragraph from a list or a quotation, not two lists', () => {
    expect(pasted('<p>intro</p><ul><li>a</li></ul><ol><li>b</li></ol><blockquote><p>q</p></blockquote>')).toBe(
      '<p>intro</p><p></p><ul><li><p>a</p></li></ul><ol><li><p>b</p></li></ol><blockquote><p>q</p></blockquote>',
    )
  })

  it('leaves a copy of the editor itself alone', () => {
    const own = '<p data-pm-slice="1 1 []">one</p><p>two</p>'
    expect(spacePastedParagraphs(own)).toBe(own)
    expect(pasted(own)).toBe('<p>one</p><p>two</p>')
  })

  it('gives back the HTML unchanged when nothing is added', () => {
    const html = '<meta charset="utf-8"><div>one</div><div>two</div>'
    expect(spacePastedParagraphs(html)).toBe(html)
  })

  it('does not apply in text only, which reads the HTML line by line', () => {
    expect(pasted('<p>one</p><p>two</p>', 'text')).toBe('one\ntwo')
  })
})
