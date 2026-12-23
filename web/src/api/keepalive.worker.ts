// A clock that keeps time while the tab is in the background, where the
// browser slows a page's own timers to once a minute.
let timer: ReturnType<typeof setInterval> | undefined;
self.onmessage = (event: MessageEvent<unknown>) => {
  clearInterval(timer);
  if (typeof event.data === 'number' && event.data > 0) timer = setInterval(() => self.postMessage(0), event.data);
};
export {};
