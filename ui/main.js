withSnail(async (ask, hear) => {
  const $ = id => document.getElementById(id);
  // ponytail: this many at a time, the rest behind a button. A list that draws only what is on screen if it ever drags.
  const PAGE = 300;
  // Before anything that can fail: the window has no frame of its own, so these are the only way to close it.
  const frame = window.__TAURI__.window.getCurrentWindow();
  $('minimize').onclick = () => frame.minimize();
  $('maximize').onclick = () => frame.toggleMaximize();
  $('close').onclick = () => frame.close();
  // A settings file that cannot be read is said, not hidden behind an empty window.
  const told = await ask('init').catch(problem => ($('notice-text').textContent = problem, $('notice').hidden = false));
  if (!told) return;
  let { settings, history, microphones, startAtLogin } = told;
  let showing = PAGE;

  // Accents and capitals do not count: «pero» finds «Però».
  const plain = text => text.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '');
  const dayOf = at => new Date(at).toDateString();

  function dayLabel(at) {
    const day = new Date(at), today = new Date(), yesterday = new Date();
    yesterday.setDate(today.getDate() - 1);
    if (dayOf(day) === dayOf(today)) return 'Today';
    if (dayOf(day) === dayOf(yesterday)) return 'Yesterday';
    const year = day.getFullYear() === today.getFullYear() ? {} : { year: 'numeric' };
    return day.toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long', ...year });
  }

  function entry(said) {
    const node = $('entry').content.firstElementChild.cloneNode(true);
    const [copy, forget] = node.querySelectorAll('button');
    const seconds = Math.max(1, Math.round(said.ms / 1000));
    node.querySelector('time').textContent = new Date(said.at).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
    node.querySelector('p').textContent = said.text;
    node.querySelector('.spoken i').style.width = Math.min(160, seconds * 4) + 'px';
    node.querySelector('.meta').textContent = `${seconds} s spoken` + (said.processingMs ? ` · ${(said.processingMs / 1000).toFixed(1)} s wait` : '');
    copy.onclick = async () => {
      await navigator.clipboard.writeText(said.text);
      copy.textContent = 'Copied';
      setTimeout(() => copy.textContent = 'Copy', 1200);
    };
    // No undo, so it takes two clicks: the second within 3 seconds.
    forget.onclick = async () => {
      if (!forget.classList.contains('sure')) {
        forget.classList.add('sure');
        forget.textContent = 'Confirm';
        return setTimeout(() => (forget.classList.remove('sure'), forget.textContent = 'Delete'), 3000);
      }
      await ask('forget', { at: said.at });
      history = history.filter(other => other.at !== said.at);
      draw();
    };
    return node;
  }

  function draw() {
    const words = plain($('search').value).split(/\s+/).filter(Boolean);
    const found = history.filter(said => words.every(word => plain(said.text).includes(word)));
    const perDay = {};
    for (const said of found) perDay[dayOf(said.at)] = (perDay[dayOf(said.at)] || 0) + 1;
    const nodes = [];
    let day;
    for (const said of found.slice(0, showing)) {
      if (dayOf(said.at) !== day) {
        day = dayOf(said.at);
        const head = $('day').content.firstElementChild.cloneNode(true);
        head.querySelector('.label').textContent = dayLabel(said.at);
        head.querySelector('.count').textContent = perDay[day] === 1 ? '1 dictation' : `${perDay[day]} dictations`;
        nodes.push(head);
      }
      nodes.push(entry(said));
    }
    if (!found.length) {
      const empty = document.createElement('p');
      empty.className = 'empty';
      empty.textContent = history.length ? 'No dictation has all of these words.' : `Nothing dictated yet. Press ${settings.hotkey} and speak.`;
      nodes.push(empty);
    }
    if (found.length > showing) {
      const more = document.createElement('button');
      more.className = 'more';
      more.textContent = `Show older (${found.length - showing} more)`;
      more.onclick = () => (showing += PAGE, draw());
      nodes.push(more);
    }
    $('list').replaceChildren(...nodes);
  }

  const LABELS = { ready: 'Ready', listening: 'Listening', writing: 'Writing', problem: 'Problem' };
  function status(signal) {
    // The loop says «ready» only once, and after a dictation that was thrown away.
    const now = ['pasted', 'nothing'].includes(signal?.kind) ? 'ready' : signal?.kind in LABELS ? signal.kind : 'starting';
    $('chip').dataset.state = $('engine').dataset.state = now;
    $('chip-label').textContent = LABELS[now] || 'Starting';
    $('notice').hidden = now !== 'problem';
    $('notice-text').textContent = signal?.message ? signal.message[0].toUpperCase() + signal.message.slice(1) : '';
    // A fresh install has no engine yet: the script that comes with Snail downloads it.
    $('get-engine').hidden = !/^(speech engine|speech model|voice detection model) not found/.test(signal?.message || '');
    $('get-engine').disabled = false;
    if (now !== 'listening') meter(0);
  }

  // Loudness from 0 (-60 dBFS) to 1: speech sits between these two.
  const QUIET = 0.2, LOUD = 0.75;
  function meter(level) {
    const lit = Math.round(Math.min(1, Math.max(0, (level - QUIET) / (LOUD - QUIET))) * 8);
    [...$('meter').children].forEach((step, i) => step.classList.toggle('on', i < lit));
  }

  function fill() {
    $('keys').replaceChildren(...settings.hotkey.split('+').map(key => Object.assign(document.createElement('kbd'), { textContent: key.trim() })));
    $('microphone').replaceChildren(new Option('The one Windows uses', ''), ...microphones.map(name => new Option(name, name)));
    // One that is unplugged today stays chosen.
    if (settings.microphone && !microphones.includes(settings.microphone)) $('microphone').add(new Option(settings.microphone + ' (not found)', settings.microphone));
    $('microphone').value = settings.microphone;
    $('language').value = settings.language;
    $('hotkey').value = settings.hotkey;
    $('mode').value = settings.mode;
    // Ctrl+Win has no key of its own to hold: it starts and stops in either mode.
    const tapOnly = /^(ctrl\s*\+\s*win|win\s*\+\s*ctrl)$/i.test(settings.hotkey.trim());
    $('mode-help').textContent = settings.mode !== 'hold' ? 'Once to start, once to stop' : tapOnly ? 'Ctrl+Win cannot be held: once to start, once to stop' : 'Speak while you hold it';
    $('keep').setAttribute('aria-checked', settings.keepOnClipboard);
    $('login').setAttribute('aria-checked', startAtLogin);
    $('engine-label').textContent = 'Speech model · ' + settings.model.split(/[\\/]/).pop().replace(/^ggml-|\.bin$/g, '');
  }

  async function save(change) {
    const next = { ...settings, ...change };
    try {
      await ask('save_settings', { settings: next });
      settings = next;
      $('hotkey').classList.remove('wrong');
      $('hotkey-help').classList.remove('wrong');
      $('hotkey-help').textContent = 'Like Ctrl+Alt+Space or F9';
      fill();
      if (!history.length) draw();
    } catch (problem) {
      // Only the shortcut can be refused.
      $('hotkey').classList.add('wrong');
      $('hotkey-help').classList.add('wrong');
      $('hotkey-help').textContent = 'Not a shortcut. Try Ctrl+Alt+Space';
    }
  }

  $('microphone').onchange = event => save({ microphone: event.target.value });
  $('language').onchange = event => save({ language: event.target.value });
  $('mode').onchange = event => save({ mode: event.target.value });
  $('hotkey').onchange = event => save({ hotkey: event.target.value.trim() });
  $('keep').onclick = () => save({ keepOnClipboard: !settings.keepOnClipboard });
  $('login').onclick = async () => {
    await ask('start_at_login', { on: !startAtLogin });
    startAtLogin = !startAtLogin;
    fill();
  };

  function panel(open) {
    $('settings').hidden = !open;
    $('gear').setAttribute('aria-expanded', open);
  }
  $('gear').onclick = () => panel($('settings').hidden);
  $('get-engine').onclick = async () => {
    $('get-engine').disabled = true;
    try {
      await ask('get_engine');
      $('notice-text').textContent = 'Downloading in the window that just opened. Snail starts again when it is done.';
      $('get-engine').hidden = true;
    } catch (problem) {
      $('notice-text').textContent = problem;
      $('get-engine').disabled = false;
    }
  };
  $('close-settings').onclick = () => panel(false);
  $('search').oninput = () => (showing = PAGE, draw());

  fill();
  draw();
  await hear('signal', async signal => {
    if (signal.kind === 'level') return meter(signal.bars.at(-1));
    if (signal.kind === 'busy') return;
    if (signal.kind === 'pasted') history.unshift(signal.dictation);
    // A dictation can be kept and then fail to be typed: the file knows.
    if (signal.kind === 'problem') history = (await ask('init')).history;
    if (['pasted', 'problem'].includes(signal.kind)) draw();
    status(signal);
  });

  // What was said before this page could hear it: «ready», or the problem that kept Snail from starting.
  status(await ask('state'));
});
