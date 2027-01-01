// The script of a page with a map on it (area 22, "A map on a page"). It is
// begun by the page's own script, and is sent as it is written here.
//
// The server draws each place as a link, and those stay when anything below
// can't be done: the browser can't draw a map, or the map service can't be
// reached. The library that draws one is fetched from the app itself, and only
// once the map is nearly in view, so nobody who doesn't reach it is known to
// the map service.
//
// A newer page keeps the map there is, where its reader has moved it, and only
// its pins change: each is known by the page it opens, and slides to where that
// is now.
(() => {
  'use strict';
  const SHEET = `@layer jadpo{
.map>div{position:absolute;inset:0;overflow:hidden;visibility:hidden}
.map[data-drawn]{overflow:hidden}
.map[data-drawn]>div{visibility:visible}
.map canvas{position:absolute;inset:0 auto auto 0}
.map canvas:focus-visible{outline-offset:-3px}
@media(prefers-color-scheme:dark){.map>div:not([data-as-it-is]) canvas{filter:brightness(1.9)}}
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

  let fetching;
  function fetched({ library: address, hash, worker }) {
    fetching ??= new Promise((done, fail) => {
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
        fetching = undefined; // The next map tries again.
        script.remove();
        fail(new Error('The map library could not be fetched'));
      };
      document.head.append(script);
    });
    return fetching;
  }

  const FIT = { padding: 56, maxZoom: 14 };
  const SLIDE = 800; // How long a pin takes to where it is now, in milliseconds.
  const where = (link) => link.dataset.at.split(',').map(Number);
  // Each link by the page it opens, or else its name. Two alike are told apart
  // by their order.
  function known(links) {
    const all = new Map();
    for (const link of links) {
      const name = link.dataset.to || link.textContent;
      let nth = 0;
      while (all.has(`${nth} ${name}`)) nth += 1;
      all.set(`${nth} ${name}`, link);
    }
    return all;
  }

  jadpo.start('map', (el) => {
    const given = JSON.parse(el.getAttribute('data-given'));
    let links = [...el.querySelectorAll('a[data-at]')];
    const pins = new Map();
    const calm = matchMedia('(prefers-reduced-motion: reduce)');
    const dark = matchMedia('(prefers-color-scheme: dark)');
    const style = () => (dark.matches ? given.dark : given.light);
    const restyle = () => map?.setStyle(style());
    const box = document.createElement('div');
    box.toggleAttribute('data-as-it-is', !!given.as_it_is);
    let map;
    let library; // Once the map is drawn.
    let moved = false; // Whether its reader has chosen what it shows.
    let last; // The pin the keyboard was on last.
    let stopped = false;

    // The links are what there is again.
    function without(error) {
      if (stopped) return;
      stop();
      delete work.renew; // A newer page's is begun anew.
      box.remove();
      console.warn('The map was not drawn, so its places stay as links.', error);
    }

    function added(link) {
      const mark = document.createElement('a');
      mark.append(Object.assign(document.createElement('span'), { textContent: link.textContent }));
      const pin = { mark, at: where(link) };
      // The browser would move what the map is drawn in, not the map.
      mark.addEventListener('focus', () => {
        for (const held of [box, ...box.querySelectorAll('div')]) held.scrollTo(0, 0);
        // A newer page puts the keyboard back on the pin it was on, which
        // doesn't move the map.
        const again = last === mark;
        last = mark;
        if (again || !mark.matches(':focus-visible') || map.getBounds().contains(pin.at)) return;
        moved = true;
        map.panTo(pin.at);
      });
      mark.addEventListener('focusout', ({ relatedTarget }) => { if (relatedTarget) last = null; });
      pin.marker = new library.Marker({ element: mark }).setLngLat(pin.at).addTo(map);
      if (link === document.activeElement) setTimeout(() => mark.focus());
      return pin;
    }

    function slide(pin, at) {
      if (at.join() === pin.at.join()) return;
      pin.at = at;
      cancelAnimationFrame(pin.frame);
      if (calm.matches) {
        pin.marker.setLngLat(at);
        return;
      }
      const { lng, lat } = pin.marker.getLngLat();
      const across = ((((at[0] - lng) % 360) + 540) % 360) - 180; // The short way round.
      const began = performance.now();
      const step = (now) => {
        const left = Math.min(1, Math.max(0, 1 - (now - began) / SLIDE)) ** 3;
        pin.marker.setLngLat(left ? [lng + across * (1 - left), at[1] + (lat - at[1]) * left] : at);
        if (left) pin.frame = requestAnimationFrame(step);
      };
      pin.frame = requestAnimationFrame(step);
    }

    function put() {
      const now = known(links);
      for (const [which, pin] of pins) {
        if (now.has(which)) continue;
        const on = pin.mark === document.activeElement;
        cancelAnimationFrame(pin.frame);
        pin.marker.remove();
        pins.delete(which);
        if (on) map.getCanvas().focus({ preventScroll: true });
      }
      for (const [which, link] of now) {
        if (!pins.has(which)) pins.set(which, added(link));
        const pin = pins.get(which);
        const name = pin.mark.firstChild;
        if (name.textContent !== link.textContent) name.textContent = link.textContent;
        pin.mark.href = link.dataset.to || link.href;
        pin.mark.rel = link.rel;
        slide(pin, where(link));
      }
    }

    function around(held = library) {
      const bounds = new held.LngLatBounds();
      for (const link of links) bounds.extend(where(link));
      return bounds;
    }

    // What a newer page has in the map's place. What it is drawn in never
    // leaves the page, or the keyboard would lose its pin.
    function renew(theirs) {
      const on = [...known(links)].find(([, link]) => link === document.activeElement);
      links = [...theirs.querySelectorAll('a[data-at]')];
      for (const old of [...el.children]) if (old !== box) old.remove();
      for (const one of [...theirs.children]) {
        const credit = one.localName === 'small';
        if (library) one.hidden = !credit;
        if (credit || !box.isConnected) el.append(one);
        else box.before(one);
      }
      if (on) (known(links).get(on[0]) ?? links[0])?.focus({ preventScroll: true });
      if (!library) return;
      put();
      if (moved || links.every((link) => map.getBounds().contains(where(link)))) return;
      map.fitBounds(around(), FIT);
    }

    function nearer() {
      const held = document.createElement('div');
      held.className = 'nearer';
      for (const [sign, says, by] of [['+', given.words.in, 1], ['\u2212', given.words.out, -1]]) {
        const button = document.createElement('button');
        Object.assign(button, { type: 'button', textContent: sign, ariaLabel: says });
        button.addEventListener('click', () => {
          moved = true;
          map.easeTo({ zoom: Math.round(map.getZoom()) + by });
        });
        held.append(button);
      }
      return held;
    }

    async function draw() {
      const held = await fetched(given);
      if (stopped) return;
      el.querySelector(':scope>small').before(box);
      map = new held.Map({
        container: box,
        style: style(),
        bounds: around(held),
        fitBoundsOptions: FIT,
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
      // Only what its reader does has an event of the browser's behind it.
      map.on('movestart', ({ originalEvent }) => { moved ||= !!originalEvent; });
      let styled = false;
      map.once('style.load', () => { styled = true; });
      // Without its style there is no map. A part of it that can't be fetched
      // leaves a gap.
      map.on('error', ({ error }) => { if (!styled) without(error); });
      map.once('load', () => {
        if (stopped) return;
        library = held;
        put();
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
      for (const { frame } of pins.values()) cancelAnimationFrame(frame);
      map?.remove();
    }
    const work = { stop: () => { if (!stopped) stop(); }, renew };
    return work;
  });
})();
