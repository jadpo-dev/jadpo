// The script of a page with a map on it (area 22, "A map on a page"). It is
// begun by the page's own script, and is sent as it is written here.
//
// The server draws each place as a link, and those stay when anything below
// can't be done: the browser can't draw a map, or the map service can't be
// reached. The library that draws one is fetched from the app itself, and only
// once the map is nearly in view, so nobody who doesn't reach it is known to
// the map service.
(() => {
  'use strict';
  const SHEET = `@layer jadpo{
.map>div{position:absolute;inset:0;overflow:hidden;visibility:hidden}
.map[data-drawn]{overflow:hidden}
.map[data-drawn]>div{visibility:visible}
.map canvas{position:absolute;inset:0 auto auto 0}
.map canvas:focus-visible{outline-offset:-3px}
@media(prefers-color-scheme:dark){.map canvas{filter:brightness(1.9)}}
.map .maplibregl-canvas-container{cursor:grab}
.map .maplibregl-canvas-container:active{cursor:grabbing}
.map .maplibregl-canvas{touch-action:pan-x pan-y}
.map .maplibregl-cooperative-gesture-screen{display:none}
.map .maplibregl-marker{position:absolute;inset:0 auto auto 0;display:grid;place-items:center;width:2.75rem;height:2.75rem;text-decoration:none;will-change:transform}
.map .maplibregl-marker::before{content:"";width:1.25rem;height:1.25rem;border:3px solid #fff;border-radius:50%;background:var(--brand);box-shadow:0 1px 4px #0008}
.map .maplibregl-marker>span{position:absolute;bottom:100%;width:max-content;max-width:12rem;padding:.25rem .625rem;border-radius:var(--corner);background:var(--text);color:var(--page);font-size:.875rem;visibility:hidden}
.map .maplibregl-marker:is(:hover,:focus-visible){z-index:1}
.map .maplibregl-marker:is(:hover,:focus-visible)>span{visibility:visible}
.map .nearer{position:absolute;inset-block-start:.75rem;inset-inline-end:.75rem;display:grid;gap:.25rem}
.map .nearer button{width:2.75rem;height:2.75rem;min-height:0;margin:0;padding:0;border:1px solid var(--edge);border-radius:var(--corner);background:var(--page);color:var(--text);font-size:1.25rem;line-height:1}
.map>small{position:absolute;z-index:1;inset-block-end:0;inset-inline-end:0;padding:.125rem .5rem;border-start-start-radius:var(--corner);background:var(--page);font-size:.75rem}
.map>small a{color:inherit}
}`;

  let library;
  function fetched({ library: address, hash, worker }) {
    library ??= new Promise((done, fail) => {
      const script = document.createElement('script');
      Object.assign(script, { type: 'module', src: address, integrity: hash });
      script.onload = () => {
        const held = globalThis.jadpoMapLibrary;
        if (!held) return fail(new Error('The map library did not begin'));
        held.setWorkerUrl(new URL(worker, location.href).href);
        const sheet = new CSSStyleSheet();
        sheet.replaceSync(SHEET);
        document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
        done(held);
      };
      script.onerror = () => {
        library = undefined; // The next map tries again.
        script.remove();
        fail(new Error('The map library could not be fetched'));
      };
      document.head.append(script);
    });
    return library;
  }

  jadpo.start('map', (el) => {
    const given = JSON.parse(el.getAttribute('data-given'));
    const links = [...el.querySelectorAll('a[data-at]')];
    const dark = matchMedia('(prefers-color-scheme: dark)');
    const style = () => (dark.matches ? given.dark : given.light);
    const restyle = () => map?.setStyle(style());
    const box = document.createElement('div');
    let map;
    let stopped = false;

    // The links are what there is again.
    function without(error) {
      if (stopped) return;
      stop();
      box.remove();
      console.warn('The map was not drawn, so its places stay as links.', error);
    }

    function pin(link, Marker) {
      const at = link.dataset.at.split(',').map(Number);
      const mark = document.createElement('a');
      const name = document.createElement('span');
      name.textContent = link.textContent;
      mark.append(name);
      mark.href = link.dataset.to || link.href;
      mark.rel = link.rel;
      // The browser would move what the map is drawn in, not the map.
      mark.addEventListener('focus', () => {
        for (const held of [box, ...box.querySelectorAll('div')]) held.scrollTo(0, 0);
        if (mark.matches(':focus-visible') && !map.getBounds().contains(at)) map.panTo(at);
      });
      new Marker({ element: mark }).setLngLat(at).addTo(map);
      if (link === document.activeElement) setTimeout(() => mark.focus());
    }

    function nearer() {
      const held = document.createElement('div');
      held.className = 'nearer';
      for (const [sign, says, by] of [['+', given.words.in, 1], ['\u2212', given.words.out, -1]]) {
        const button = document.createElement('button');
        Object.assign(button, { type: 'button', textContent: sign, ariaLabel: says });
        button.addEventListener('click', () => map.easeTo({ zoom: Math.round(map.getZoom()) + by }));
        held.append(button);
      }
      return held;
    }

    async function draw() {
      const { Map, Marker, LngLatBounds } = await fetched(given);
      if (stopped) return;
      const bounds = new LngLatBounds();
      for (const link of links) bounds.extend(link.dataset.at.split(',').map(Number));
      el.querySelector(':scope>small').before(box);
      map = new Map({
        container: box,
        style: style(),
        bounds,
        fitBoundsOptions: { padding: 56, maxZoom: 14 },
        attributionControl: false, // The server's own says who made it.
        cooperativeGestures: true, // Scrolling past it scrolls the page.
        dragRotate: false,
        pitchWithRotate: false,
        touchPitch: false,
        locale: { 'Map.Title': given.words.shown },
      });
      map.touchZoomRotate.disableRotation();
      map.keyboard.disableRotation();
      // A picture the style names and doesn't have is left out.
      map.on('styleimagemissing', ({ id }) => {
        if (!map.hasImage(id)) map.addImage(id, { width: 1, height: 1, data: new Uint8Array(4) });
      });
      let styled = false;
      map.once('style.load', () => { styled = true; });
      // Without its style there is no map. A part of it that can't be fetched
      // leaves a gap.
      map.on('error', ({ error }) => { if (!styled) without(error); });
      map.once('load', () => {
        if (stopped) return;
        for (const link of links) pin(link, Marker);
        box.append(nearer());
        for (const drawn of el.children) drawn.hidden = drawn !== box && drawn.localName !== 'small';
        el.scrollTo(0, 0);
        el.toggleAttribute('data-drawn', true);
      });
    }

    const near = new IntersectionObserver((seen) => {
      if (!seen.some((one) => one.isIntersecting)) return;
      near.disconnect();
      draw().catch(without);
    }, { rootMargin: '200px' });
    near.observe(el);
    dark.addEventListener('change', restyle);
    function stop() {
      stopped = true;
      near.disconnect();
      dark.removeEventListener('change', restyle);
      map?.remove();
    }
    return () => { if (!stopped) stop(); };
  });
})();
