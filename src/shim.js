// Runs before every page. The host calls __key(); everything else adapts a desktop to a TV page.
(() => {
  if (window !== top) return;
  const host = (message) => window.ipc.postMessage(message);
  const SELECT = 13, BACK = 8, PLAY_PAUSE = 179, PLAY = 415, PAUSE = 19, SQUARE = 1001, TRIANGLE = 1002;
  const ARROWS = { 37: [-1, 0], 38: [0, -1], 39: [1, 0], 40: [0, 1] };

  // Remember the player so play/pause can be a toggle; the TV app only binds them separately.
  let player = null, lastToggle = PAUSE;
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function () {
    player = this;
    return play.apply(this, arguments);
  };

  const nowPlaying = () => location.hash.startsWith('#/npv');

  // The thing on screen that visibly has focus.
  const focused = () => document.querySelector(`.tile--focused .tile__cover-art, .tile-shortcut--focused,
    .genre-card--focused, .media-tile-image--focused, .entity-list-row--focused, .list-button--focused,
    .button--focused, .chip--focused, .icon-button--focused, .avatar--focused, .now-playing-bar--focused`);

  // After an arrow key: tick if focus moved, nudge the item if it had nowhere to go.
  let watch = 0;
  const follow = (code, repeat, pad) => {
    const before = focused(), id = ++watch, started = performance.now();
    const check = (now) => {
      if (id !== watch) return;
      if (focused() !== before) {
        if (pad) host('move');
      } else if (now - started < 260) {
        requestAnimationFrame(check);
      } else if (before && !repeat && !nowPlaying()) {
        const [x, y] = ARROWS[code];
        before.animate([{}, { translate: `${x * 12}px ${y * 12}px` }, {}], { duration: 220, easing: 'ease-out' });
        if (pad) host('edge');
      }
    };
    requestAnimationFrame(check);
  };

  // Transport buttons work on every screen, so say what they did. Now Playing shows it already.
  const OSD = {
    [PLAY]: ['Play', 'M5 3v18l16-9z'],
    [PAUSE]: ['Pause', 'M5 3h5v18H5zM14 3h5v18h-5z'],
    33: ['Next', 'M4 3v18l12-9zM17 3h3v18h-3z'],
    34: ['Previous', 'M20 3v18L8 12zM4 3h3v18H4z'],
    412: ['Rewind', 'M12 4v16L2 12zM22 4v16l-10-8z'],
    417: ['Fast forward', 'M12 4v16l10-8zM2 4v16l10-8z'],
  };
  let osd;
  const announce = (code) => {
    if (!OSD[code] || nowPlaying()) return;
    if (!osd) {
      osd = document.createElement('div');
      osd.id = 'host-osd';
      osd.setAttribute('role', 'status');
      const icon = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      icon.setAttribute('viewBox', '0 0 24 24');
      icon.append(document.createElementNS('http://www.w3.org/2000/svg', 'path'));
      osd.append(icon, document.createElement('span'));
      document.body.append(osd);
    }
    const [label, path] = OSD[code];
    osd.querySelector('path').setAttribute('d', path);
    osd.querySelector('span').textContent = label;
    for (const animation of osd.getAnimations()) animation.cancel();
    const away = { opacity: 0, scale: 0.9 };
    osd.animate([away, { opacity: 1, scale: 1, offset: 0.12 }, { opacity: 1, scale: 1, offset: 0.85 }, away], { duration: 1300, easing: 'ease-out' });
  };

  const react = (type, code, repeat, pad) => {
    if (type === 'keyup') {
      document.querySelectorAll('[data-pressed]').forEach((element) => element.removeAttribute('data-pressed'));
    } else if (ARROWS[code]) follow(code, repeat, pad);
    else if (code === SELECT) focused()?.setAttribute('data-pressed', '');
    else if (!repeat) announce(code);
  };

/*__KEYBOARD__*/
  // Keys whose press went to the keyboard; their release must not reach the app, or closing the
  // keyboard with Back would also leave the page.
  const taken = new Set();

  const press = (type, code, repeat, pad) => {
    if (type === 'keyup' ? taken.delete(code) : keyboard.isOpen) {
      if (type === 'keydown') {
        taken.add(code);
        keyboard.press(code, repeat, pad);
      }
      return;
    }
    if (code === TRIANGLE || (code === SQUARE && repeat)) return;
    if (code === SQUARE) code = PLAY_PAUSE;
    if (code === PLAY_PAUSE) {
      if (type === 'keydown') {
        const playing = player ? !player.paused : lastToggle === PLAY;
        lastToggle = playing ? PAUSE : PLAY;
      }
      code = lastToggle;
    }
    react(type, code, repeat, pad);
    (document.activeElement || document).dispatchEvent(new KeyboardEvent(type, {
      keyCode: code, which: code, repeat, bubbles: true, cancelable: true, composed: true,
    }));
  };

  window.__key = (type, code, repeat) => press(type, code, repeat, true);

  // With the search box highlighted, typing on a real keyboard goes straight into it.
  const startsSearch = (event) => {
    const plain = event.key.length === 1 && event.key !== ' ' && !event.ctrlKey && !event.altKey && !event.metaKey;
    const box = plain && document.querySelector('.search-bar--focused .search-bar__input');
    box?.click(); // focuses it before the letter lands, but only after this handler returns
    return Boolean(box);
  };

  // Desktop keys the TV app does not know.
  const keys = { Escape: BACK, BrowserBack: BACK, ' ': PLAY_PAUSE };
  for (const type of ['keydown', 'keyup']) {
    window.addEventListener(type, (event) => {
      if (!event.isTrusted) return;
      if (event.key === 'F11') {
        if (type === 'keydown' && !event.repeat) host('fullscreen');
      } else if (type === 'keyup' ? taken.delete(event.code) : keyboard.isOpen) {
        if (type === 'keydown') {
          taken.add(event.code);
          if (!keyboard.type(event)) return event.stopImmediatePropagation(); // types normally
        }
      } else if (type === 'keydown' && startsSearch(event)) {
        taken.add(event.code);
        return event.stopImmediatePropagation();
      } else if (keys[event.key]) {
        press(type, keys[event.key], event.repeat, false);
      } else {
        react(type, event.keyCode, event.repeat, false);
        return;
      }
      event.preventDefault();
      event.stopImmediatePropagation();
    }, true);
  }

  // The app's own "exit" ends in window.close().
  window.close = () => host('exit');

  // Minimising must not look like leaving the app: Spotify's player can stop when hidden.
  Object.defineProperty(document, 'hidden', { get: () => false });
  Object.defineProperty(document, 'visibilityState', { get: () => 'visible' });
  document.addEventListener('visibilitychange', (event) => event.stopImmediatePropagation(), true);

  // The app picks the smallest artwork that fits a 1920x1080 screen. On larger screens, report
  // widths as they will look once enlarged so that its own choice comes out sharp.
  const SCALE = __SCALE__;
  if (SCALE > 1) {
    const shrink = (node) => {
      if (!node || typeof node !== 'object') return;
      if (Array.isArray(node.sources)) {
        for (const source of node.sources) {
          if (!source?.url) continue;
          for (const side of ['width', 'height', 'maxWidth', 'maxHeight']) {
            if (source[side] > 0) source[side] /= SCALE;
          }
        }
      }
      Object.values(node).forEach(shrink);
    };
    const parse = JSON.parse;
    JSON.parse = function (text) {
      const value = parse.apply(this, arguments);
      if (typeof text === 'string' && text.includes('"sources"')) shrink(value);
      return value;
    };
    Response.prototype.json = async function () { return JSON.parse(await this.text()); };
  }

  // Some views are offered one small cover only, but the size is part of the address.
  const larger = [['/ab67616d00004851', '/ab67616d00001e02']]; // albums, 64 -> 300 px
  if (SCALE > 1) {
    larger.push( // 300 -> 640 px
      ['/ab67616d00001e02', '/ab67616d0000b273'], // albums
      ['/ab67706c0000da84', '/ab67706c0000bebb'], // playlists with their own cover
      ['/ab67706f00000002', '/ab67706f00000003'], // Spotify's playlists
      ['/ab67616100005174', '/ab6761610000e5eb'], // artists
      ['/ab67656300005f1f', '/ab6765630000ba8a'], // podcasts
      ['/liked-songs-300.png', '/liked-songs-640.png'],
      ['//mosaic.scdn.co/300/', '//mosaic.scdn.co/640/'],
    );
  }
  const sharpen = (url) => larger.reduce((result, [small, large]) => result.replace(small, large), String(url));
  const image = HTMLImageElement.prototype;
  const src = Object.getOwnPropertyDescriptor(image, 'src');
  const load = (element, url) => {
    const large = sharpen(url);
    if (large !== String(url)) {
      element.addEventListener('error', (event) => {
        if (element.src !== large) return;
        event.stopImmediatePropagation();
        src.set.call(element, url); // no larger version after all
      }, { once: true });
    }
    src.set.call(element, large);
  };
  Object.defineProperty(image, 'src', { ...src, set(url) { load(this, url); } });
  image.setAttribute = function (name, value) {
    if (name === 'src') load(this, value);
    else Element.prototype.setAttribute.call(this, name, value);
  };

  const motion = new CSSStyleSheet();
  motion.replaceSync(`__MOTION__ __KEYBOARD_CSS__`);
  document.adoptedStyleSheets.push(motion);

  // Spotify only uses its sharp icon sheet from 2x up; between 1x and 2x it stretches the 1x one.
  document.addEventListener('DOMContentLoaded', () => {
    const css = document.querySelector('link[rel=stylesheet][href*="/css/spotifytv"]');
    if (!css) return;
    const icons = new CSSStyleSheet();
    icons.replaceSync(`@media (min-resolution: 1.01dppx) {
      .icon { background-image: url("${new URL('../images/icons@2x.png', css.href)}"); background-size: 402px 325px }
    }`);
    document.adoptedStyleSheets.push(icons);
  });

  // Hide the mouse pointer when it is not being used.
  const idle = new CSSStyleSheet();
  idle.replaceSync('* { cursor: none !important }');
  let timer;
  const wake = () => {
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter((sheet) => sheet !== idle);
    clearTimeout(timer);
    timer = setTimeout(() => document.adoptedStyleSheets.push(idle), 2500);
  };
  window.addEventListener('mousemove', wake, { passive: true });
  wake();
})();
