// What a page is held to (area 22, "Made for everyone"): quick to load, and
// usable by everyone. Jadpo's own tests (`jadpo-cli`'s
// tests/page_quality/check.mjs) and `jadpo pages check` both run this file in
// the page, so an app's pages are held to what Jadpo's are. It is one
// expression: an object whose functions each give what they found wrong, as
// `{ check, what, element }`, `check` being the same from release to release.
//
// Nothing here is timed, so a busy machine changes no answer: what makes a
// page slow is counted instead (what it is sent, what it waits for, what
// moves it about).
(() => {
  // The most a page may be sent as, compressed, before its pictures: its
  // first ten round trips' worth on a slow phone connection.
  const MOST = 60_000;
  // The most of it that is style, which nothing shows before it is read.
  const MOST_STYLE = 20_000;

  const part = (el, most = 160) => el.outerHTML.slice(0, most);

  async function size(text) {
    const packed = new Blob([text]).stream().pipeThrough(new CompressionStream('gzip'));
    return (await new Response(packed).arrayBuffer()).byteLength;
  }

  return {
    /** The screens each page is opened at, and the narrowest it is held to. */
    screens: [
      { name: 'a phone in the light', width: 390, height: 844, scheme: 'light' },
      { name: 'a wide screen in the dark', width: 1280, height: 800, scheme: 'dark' },
    ],
    // Which is also a wide one at 400%.
    narrowest: { name: 'the narrowest screen', width: 320, height: 844 },

    /** What is wrong with how much `html`, the page as it was sent, sends. */
    async weighed(html) {
      const wrong = [];
      const all = await size(html);
      if (all > MOST) wrong.push({ check: 'page-size', what: `it is ${all} bytes compressed, over ${MOST}`, bytes: all, most: MOST });
      const style = await size([...html.matchAll(/<style[^>]*>([^]*?)<\/style>/g)].map(([, held]) => held).join('\n'));
      if (style > MOST_STYLE) wrong.push({ check: 'style-size', what: `its style is ${style} bytes compressed, over ${MOST_STYLE}`, bytes: style, most: MOST_STYLE });
      return wrong;
    },

    /** What the page waits for, loads from elsewhere or is moved about by. */
    async loads() {
      const wrong = [];
      const say = (check, what, el) => wrong.push({ check, what, element: part(el) });
      for (const el of document.querySelectorAll('script[src]')) {
        const late = el.defer || el.async || el.type === 'module';
        // One at the end of the page holds nothing up.
        if (!late && el.compareDocumentPosition(document.querySelector('main') ?? document.body) & Node.DOCUMENT_POSITION_FOLLOWING) {
          say('script-waited-for', 'a script the page waits for', el);
        }
      }
      for (const el of document.querySelectorAll('link[rel~="stylesheet"]')) say('style-waited-for', 'a style sheet the page waits for', el);
      for (const el of document.querySelectorAll('script[src], link[href]:not([rel~="canonical"])')) {
        const to = new URL(el.src || el.href);
        if (to.origin !== location.origin) say('other-site', 'loaded from another site', el);
      }
      // Jadpo's own pictures; an app sizes those in its components itself. Each
      // is given one shape and then another, which whoever serves the page
      // answers: where its height follows, the page has to have kept some room
      // for it.
      for (const el of document.querySelectorAll('img:is(.photo, .picture)')) {
        if (el.hasAttribute('width') && el.hasAttribute('height')) continue;
        if (/\d/.test(getComputedStyle(el).aspectRatio)) continue;
        const before = ['src', 'loading'].map((name) => [name, el.getAttribute(name)]);
        el.loading = 'eager';
        const heights = [];
        for (const shape of ['300x100', '100x300']) {
          el.src = `/_jadpo/check/${shape}.svg`;
          await el.decode();
          heights.push(el.offsetHeight);
        }
        for (const [name, held] of before) {
          if (held === null) el.removeAttribute(name);
          else el.setAttribute(name, held);
        }
        if (heights[0] !== heights[1]) say('picture-room', 'a picture that moves the page as it comes, with no room kept for it', el);
      }
      return wrong;
    },

    /** Whether the page has to be scrolled sideways, and by what. */
    sideways() {
      const { scrollWidth, clientWidth } = document.scrollingElement;
      if (scrollWidth <= clientWidth) return [];
      // What a part that scrolls by itself holds makes no page wider.
      const held = (el) => {
        for (let up = el.parentElement; up && up !== document.body; up = up.parentElement) {
          if (getComputedStyle(up).overflowX !== 'visible') return true;
        }
        return false;
      };
      const widest = [...document.querySelectorAll('body *')]
        .find((el) => el.getBoundingClientRect().right > clientWidth + 1 && !held(el));
      return [{
        check: 'sideways',
        what: `it is ${scrollWidth} wide on a screen of ${clientWidth}`,
        element: widest ? part(widest, 120) : 'nothing in particular',
        wide: scrollWidth,
        screen: clientWidth,
      }];
    },

    /** What axe finds: the page as it is, then with each thing that opens open. */
    async reached() {
      const wrong = new Map();
      const run = async (where, how) => {
        const { violations } = await window.axe.run(where, { resultTypes: ['violations'] });
        for (const { id, help, nodes } of violations) {
          for (const { html, any, target } of nodes) {
            // Told once, where it is first met.
            const key = `${id} ${target}`;
            if (wrong.has(key)) continue;
            const [first] = any;
            const fault = { check: id, how, what: help, element: html.slice(0, 200), selector: String(target), message: first?.message };
            if (id === 'color-contrast' && first?.data?.fgColor) {
              const { fgColor, bgColor, contrastRatio, expectedContrastRatio } = first.data;
              fault.colours = { text: fgColor, behind: bgColor, ratio: contrastRatio, needed: parseFloat(expectedContrastRatio) };
            }
            wrong.set(key, fault);
          }
        }
      };
      await run(document, '');
      for (const el of document.querySelectorAll('details:not([open])')) el.open = true;
      await run(document, 'unfolded');
      for (const el of document.querySelectorAll('dialog')) {
        if (el.open) el.close();
        el.showModal();
        await run(el, 'in its dialog');
        el.close();
      }
      for (const el of document.querySelectorAll('[popover]')) {
        el.showPopover();
        await run(el, 'in its menu');
        el.hidePopover();
      }
      return [...wrong.values()];
    },

    /** The addresses on this site the page links to, files it saves left out. */
    links() {
      const found = [...document.querySelectorAll('a[href]:not([download])')]
        .map((el) => new URL(el.href))
        .filter(({ origin }) => origin === location.origin)
        .map(({ pathname, search }) => pathname + search);
      return [...new Set(found)];
    },
  };
})()
