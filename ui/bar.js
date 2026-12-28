withSnail(async (ask, hear) => {
  const $ = id => document.getElementById(id);
  const pill = $('pill');
  // Loudness from 0 (-60 dBFS) to 1: speech sits between these two. A bar is 3 px at rest and 22 at its loudest.
  const QUIET = 0.2, LOUD = 0.75;
  let since = 0, leaving;

  function show(state, forMs) {
    clearTimeout(leaving);
    pill.dataset.state = state;
    if (forMs) leaving = setTimeout(hide, forMs);
  }

  function hide() {
    clearTimeout(leaving);
    delete pill.dataset.state;
    ask('hide_bar');
  }

  function on(signal) {
    switch (signal?.kind) {
      case 'listening':
        since = Date.now();
        $('timer').textContent = '0:00';
        [...$('bars').children].forEach(bar => bar.style.height = '');
        return show('listening');
      case 'level':
        return signal.bars.forEach((level, i) => {
          const bar = $('bars').children[i];
          if (bar) bar.style.height = 3 + 19 * Math.min(1, Math.max(0, (level - QUIET) / (LOUD - QUIET))) + 'px';
        });
      case 'writing':
        return show('writing');
      case 'pasted':
        $('pasted').textContent = signal.onClipboard ? 'On the clipboard' : 'Pasted';
        $('wait').textContent = signal.onClipboard ? 'Ctrl+V' : (signal.dictation.processingMs / 1000).toFixed(1) + ' s';
        return show('pasted', signal.onClipboard ? 4000 : 1200);
      case 'nothing':
        return show('nothing', 1200);
      case 'problem':
        $('message').textContent = signal.message[0].toUpperCase() + signal.message.slice(1);
        return show('problem', 4000);
      case 'ready':
        return hide();
    }
  }

  setInterval(() => {
    const seconds = Math.floor((Date.now() - since) / 1000);
    if (pill.dataset.state === 'listening') $('timer').textContent = Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0');
  }, 250);
  // The dictation is thrown away at once for the eye; Snail says «ready» when it has let go of it.
  document.querySelectorAll('.cancel').forEach(button => button.onclick = () => (ask('cancel'), hide()));

  await hear('signal', on);
  // A problem at the start comes before this page is there to hear it.
  on(await ask('state'));
});
