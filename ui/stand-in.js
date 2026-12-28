// Answers in place of Snail when a page is opened as a plain file, to look at it without the app: made-up dictations,
// no engine. api.js loads this only when there is no app around the page.
//   index.html?state=listening   ready (default), listening, writing, pasted, nothing, problem, noengine
//   index.html?settings          with the settings open
//   index.html?q=some+words      with a search typed in
//   bar.html?state=writing
(() => {
  const asked = new URLSearchParams(location.search);
  const at = (daysAgo, time) => {
    const day = new Date();
    day.setDate(day.getDate() - daysAgo);
    day.setHours(...time.split(':'), 0, 0);
    return day.getTime();
  };
  const said = (daysAgo, time, text, ms, processingMs) => ({ at: at(daysAgo, time), text, raw: text.toLowerCase(), ms, processingMs });
  const history = [
    said(0, '14:52', 'Move the pricing section above the testimonials and change the button to Book a call. Keep the footer exactly as it is.', 12000, 600),
    said(0, '14:31', 'Short reply to Marta: the proposal is ready, I will send the link tomorrow morning before ten.', 9000, 500),
    said(0, '11:20', 'Three points for the kickoff call:\naccess to the shared drive, who approves the copy, and the date of the first delivery.', 14000, 700),
    said(1, '18:05', 'Rename the column to Waiting for feedback and move the two landing page cards into it.', 8000, 400),
    said(1, '09:40', 'Però the invoice goes out on Friday, not today.', 4000, 300),
    said(9, '16:12', 'Note for the workshop: start from the map, then the three tools, and leave ten minutes for questions.', 11000, 0),
  ];
  const settings = { hotkey: 'Ctrl+Win', mode: 'toggle', microphone: '', language: 'auto', cleanup: 'standard', words: '', keepOnClipboard: true, server: 'engine/whisper-server.exe', model: 'models/ggml-large-v3-turbo-q5_0.bin', vad: 'models/ggml-silero-v5.1.2.bin', threads: 6 };
  const signals = {
    ready: [{ kind: 'ready' }],
    listening: [{ kind: 'listening' }, { kind: 'level', bars: [0.27, 0.4, 0.6, 0.37, 0.75, 0.5, 0.33, 0.55, 0.62] }],
    writing: [{ kind: 'listening' }, { kind: 'writing', spokenMs: 12000 }],
    pasted: [{ kind: 'pasted', dictation: history[0], onClipboard: false }],
    nothing: [{ kind: 'nothing' }],
    problem: [{ kind: 'problem', message: 'the microphone is silent: unmute it, or restart the Windows Audio service' }],
    noengine: [{ kind: 'problem', message: 'speech engine not found: C:/Users/you/.snail/engine/whisper-server.exe' }],
  }[asked.get('state') || 'ready'];

  const commands = {
    init: () => ({ settings, history, microphones: ['Microphone Array (Intel)', 'Headset (WH-1000XM4)'], startAtLogin: false }),
    state: () => null,
    save_settings: ({ settings: next }) => {
      if (!/^(ctrl|alt|shift|win|space|f\d+|\w)(\s*\+\s*(ctrl|alt|shift|win|space|f\d+|\w))*$/i.test(next.hotkey)) throw 'shortcut not understood';
    },
  };
  window.__TAURI__ = {
    core: { invoke: async (command, args) => commands[command]?.(args) },
    event: { listen: async (name, heard) => void setTimeout(() => signals.forEach(payload => heard({ payload })), 30) },
    window: { getCurrentWindow: () => ({ minimize() {}, toggleMaximize() {}, close() {} }) },
  };

  // The bar's window is see-through and 360 by 56: give it that size, and the grey of the mockup to stand on.
  if (location.pathname.endsWith('bar.html')) {
    document.documentElement.style.background = '#2b2e33';
    document.body.style.cssText = 'width: 360px; height: 56px; margin: 32px auto';
  }
  setTimeout(() => {
    if (asked.has('settings')) document.getElementById('gear')?.click();
    if (asked.has('q')) {
      document.getElementById('search').value = asked.get('q');
      document.getElementById('search').dispatchEvent(new Event('input'));
    }
  }, 60);
})();
