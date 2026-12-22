  // On-screen keyboard. The TV app only focuses its text box and expects the TV to bring a keyboard.
  const keyboard = (() => {
    const TEXT = /^(text|search|email|password|url|tel)$/;
    const ROWS = [
      ['KeyQ', 'KeyW', 'KeyE', 'KeyR', 'KeyT', 'KeyY', 'KeyU', 'KeyI', 'KeyO', 'KeyP', 'BracketLeft', 'BracketRight'],
      ['KeyA', 'KeyS', 'KeyD', 'KeyF', 'KeyG', 'KeyH', 'KeyJ', 'KeyK', 'KeyL', 'Semicolon', 'Quote'],
      ['KeyZ', 'KeyX', 'KeyC', 'KeyV', 'KeyB', 'KeyN', 'KeyM', 'Comma', 'Period', 'Slash'],
    ];
    const DIGITS = [...'1234567890'];
    const SYMBOLS = [[...'@#&*-+=/()'], [...'!?\'":;,._$'], [...'%€£[]{}<>~']];
    let input = null, panel = null, current = null, letters = [], locale, shift = false, symbols = false;
    let typedByHand = false, liveTimer;

    // Same letters as the user's own keyboard, so ğ, ñ, å or я are where they belong.
    const readLayout = async () => {
      const map = await navigator.keyboard?.getLayoutMap().catch(() => null);
      letters = ROWS.map((row) => row
        .map((code) => map?.get(code) ?? (code.startsWith('Key') ? code[3].toLowerCase() : ''))
        .filter((key) => /^\p{L}$/u.test(key)));
      locale = letters.flat().includes('ı') ? 'tr' : undefined; // i -> İ
    };

    const edit = (change) => {
      if (!input) return;
      const { value } = input;
      // Email boxes have no caret API; edit at the end there.
      const start = input.selectionStart ?? value.length, end = input.selectionEnd ?? value.length;
      const [text, from] = change(value, start, end);
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, text);
      if (input.selectionStart !== null) input.setSelectionRange(from, from);
      input.dispatchEvent(new Event('input', { bubbles: true }));
    };
    const insert = (key) => {
      edit((value, start, end) => [value.slice(0, start) + key + value.slice(end), start + key.length]);
      if (shift) { shift = false; draw(); }
    };
    const erase = () => edit((value, start, end) => {
      // Whole characters, so an emoji is not cut in half.
      const from = start === end ? start - ([...value.slice(0, start)].pop()?.length ?? 0) : start;
      return [value.slice(0, from) + value.slice(end), from];
    });
    const caret = (step) => {
      if (input.selectionStart === null) return;
      const to = Math.min(input.value.length, Math.max(0, input.selectionStart + step));
      input.setSelectionRange(to, to);
    };
    const toggleShift = () => { shift = !shift; draw(); };
    const done = () => input?.blur(); // the app submits on blur

    const button = (id, label, run, hint, className = '', pressed) => {
      const element = document.createElement('button');
      element.dataset.id = id;
      element.className = className;
      element.tabIndex = -1;
      if (hint) element.append(Object.assign(document.createElement('kbd'), { textContent: hint }));
      element.append(label);
      if (pressed !== undefined) element.setAttribute('aria-pressed', pressed);
      element.onclick = () => { select(element); run(); };
      return element;
    };

    const draw = () => {
      const id = current?.dataset.id;
      const key = (text, index, row) => button(`${row}:${index}`, text, () => insert(text));
      const cased = (text) => (shift ? text.toLocaleUpperCase(locale) : text);
      const rows = [DIGITS, ...(symbols ? SYMBOLS : letters.map((row) => row.map(cased)))]
        .map((row, y) => row.map((text, x) => key(text, x, y)));
      rows.push([
        button('shift', 'Shift', toggleShift, 'L2', 'wide', shift),
        button('symbols', symbols ? 'abc' : '#+=', () => { symbols = !symbols; draw(); }, '', ''),
        button('space', 'Space', () => insert(' '), '△', 'space'),
        button('erase', 'Delete', erase, '◻', 'wide'),
        button('done', location.hash.startsWith('#/search') ? 'Search' : 'Done', done, 'R2', 'wide done'),
      ]);
      panel.replaceChildren(...rows.map((row) => {
        const line = document.createElement('div');
        line.append(...row);
        return line;
      }));
      select(panel.querySelector(`[data-id="${id}"]`) ?? panel.children[1].firstChild);
    };

    const select = (element) => {
      current?.classList.remove('current');
      current = element;
      current.classList.add('current');
    };

    const move = ([x, y], pad) => {
      const row = current.parentElement;
      let next;
      if (x) {
        const keys = [...row.children];
        next = keys[(keys.indexOf(current) + x + keys.length) % keys.length];
      } else {
        const centre = (element) => element.offsetLeft + element.offsetWidth / 2;
        const line = y < 0 ? row.previousElementSibling : row.nextElementSibling;
        next = line && [...line.children].reduce((best, element) =>
          (Math.abs(centre(element) - centre(current)) < Math.abs(centre(best) - centre(current)) ? element : best));
      }
      if (next) select(next);
      if (pad) host(next ? 'move' : 'edge');
    };

    const close = () => {
      clearTimeout(liveTimer);
      panel?.remove();
      input = panel = current = null;
      shift = symbols = false;
    };

    const open = async (element) => {
      if (input === element) return;
      close();
      input = element;
      await readLayout();
      if (input !== element || panel) return;
      panel = document.createElement('section');
      panel.id = 'host-keyboard';
      panel.setAttribute('aria-label', 'On-screen keyboard');
      if (element.getBoundingClientRect().top > innerHeight / 2) panel.dataset.side = 'top';
      panel.onmousedown = (event) => event.preventDefault(); // keep focus in the text box
      document.body.append(panel);
      draw();
    };

    // The app only searches once the box is left. Moving its address along gives results while typing.
    const searchLive = () => {
      clearTimeout(liveTimer);
      if (!location.hash.startsWith('#/search')) return;
      liveTimer = setTimeout(() => {
        const query = input?.value.trim();
        const target = `#/search${query ? `/${encodeURIComponent(query)}` : ''}`;
        if (!input || location.hash === target) return;
        // One history entry per search, so Back does not step through every letter.
        if (location.hash === '#/search') location.hash = target;
        else location.replace(target);
      }, 450);
    };

    document.addEventListener('focusin', ({ target }) => {
      if (target instanceof HTMLInputElement && TEXT.test(target.type) && !target.readOnly) open(target);
    });
    // The app blurs and refocuses its box whenever results arrive; only a lasting blur closes.
    document.addEventListener('focusout', () => setTimeout(() => {
      if (input && document.activeElement !== input) close();
    }));
    document.addEventListener('input', ({ target, isTrusted }) => {
      if (target !== input) return;
      if (isTrusted) typedByHand = true;
      searchLive();
    }, true);

    const actions = {
      [SELECT]: () => {
        const element = current;
        element.click();
        current?.animate([{ scale: 0.9 }, {}], { duration: 140 });
      },
      [BACK]: done, 417: done, 412: toggleShift, 34: () => caret(-1), 33: () => caret(1),
      [SQUARE]: erase, [TRIANGLE]: () => insert(' '),
    };
    return {
      get isOpen() {
        if (input && !input.isConnected) close();
        return input !== null;
      },
      /** A remote key while open. */
      press(code, repeat, pad) {
        if (!panel) return;
        typedByHand = false;
        if (ARROWS[code]) move(ARROWS[code], pad);
        else if (!repeat || code === SQUARE) actions[code]?.();
      },
      /** A key on a real keyboard while open. True if it was a command, false to let it type. */
      type(event) {
        const arrow = ARROWS[event.keyCode];
        if (event.key === 'Escape' || (event.key === 'Enter' && typedByHand)) done();
        else if (event.key === 'Enter' || arrow) this.press(event.keyCode, event.repeat, false);
        else return false;
        return true;
      },
    };
  })();
