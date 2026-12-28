// How a page talks to Snail: `ask` calls a command, `hear` listens for an event. Opened as a plain file, with no app
// around it, stand-in.js answers instead.
function withSnail(start) {
  const go = () => start(window.__TAURI__.core.invoke, (name, heard) => window.__TAURI__.event.listen(name, event => heard(event.payload)));
  if (window.__TAURI__) return go();
  const standIn = document.createElement('script');
  standIn.src = 'stand-in.js';
  standIn.onload = go;
  document.head.append(standIn);
}
