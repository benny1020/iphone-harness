'use strict';

const select = (id) => document.getElementById(id);
const screen = select('screen');
const target = select('target');
const pause = select('pause');
const save = select('save');
const sample = select('sample');
const screenStatus = select('screen-status');
const activity = select('activity');
const gestureHelp = select('gesture-help');
const fragment = location.hash.slice(1);
if (/^[a-f0-9]{32}$/.test(fragment)) {
  sessionStorage.setItem('harness-session', fragment);
  history.replaceState(null, '', location.pathname);
}
const session = sessionStorage.getItem('harness-session');
const controls = [...document.querySelectorAll('.controls button, .controls input, [data-demo-app], [data-button]')];
let demo = false;
let ready = false;
let busy = false;
let paused = false;
let frameInFlight = null;
let frameTimer = null;
let screenUrl = '';
let frameTag = '';
let start = null;
let recording = false;
const flowSteps = [];
const recordable = new Set(['iphone_launch_app', 'iphone_tap', 'iphone_tap_text', 'iphone_gesture',
  'iphone_press_button', 'iphone_press_key', 'iphone_type_text', 'iphone_wait_for']);

function setControls() {
  controls.forEach((control) => { control.disabled = busy || !ready; });
  pause.disabled = demo || !ready || busy;
  save.disabled = !screenUrl || busy || screen.hidden;
  select('expect-label').disabled = !recording || busy || !ready;
  select('run-flow').disabled = recording || busy || !ready || !flowSteps.length;
  select('download-flow').disabled = recording || !flowSteps.length;
}

function renderFlow() {
  const button = select('record-flow');
  button.textContent = recording ? 'Stop recording' : flowSteps.length ? 'New recording' : 'Record flow';
  button.setAttribute('aria-pressed', String(recording));
  const steps = flowSteps.map(({ label }) => {
    const row = document.createElement('li');
    row.textContent = label;
    return row;
  });
  select('flow-steps').replaceChildren(...steps);
  setControls();
}

function log(message, failed = false) {
  const node = document.createElement('li');
  if (failed) node.className = 'error';
  node.textContent = message;
  activity.prepend(node);
  while (activity.children.length > 10) activity.lastElementChild.remove();
  select('activity-empty').hidden = true;
}

async function api(path, options = {}) {
  const headers = new Headers(options.headers);
  headers.set('X-Harness-Session', session ?? '');
  const response = await fetch(path, { ...options, headers, cache: 'no-store' });
  if (response.ok || response.status === 304) return response;
  const problem = await response.json().catch(() => ({}));
  throw new Error(problem.error ?? 'Studio request failed.');
}

function renderDemo(state) {
  sample.hidden = false;
  select('placeholder').hidden = true;
  select('sample-note').textContent = state.note ?? '';
  const pages = sample.querySelectorAll('[data-page]');
  for (const page of pages) page.hidden = page.dataset.page !== state.page;
}

async function readStatus() {
  const state = await (await api('/api/status')).json();
  demo = state.demo === true;
  ready = state.ready === true;
  target.textContent = demo ? 'Demo phone' : state.transport.toUpperCase() + '  ·  ' + state.model;
  target.dataset.state = '';
  select('device').classList.toggle('real', !demo);
  if (demo) {
    screenStatus.textContent = 'Interactive demo';
    gestureHelp.textContent = 'Open an app on the sample screen.';
    select('dimensions').textContent = 'Sample screen';
    renderDemo(state);
  }
  setControls();
}

async function readFrame() {
  if (demo || paused || !ready || busy || document.hidden || frameInFlight) return;
  frameInFlight = (async () => {
    try {
      const headers = frameTag ? { 'If-None-Match': frameTag } : {};
      const response = await api('/api/screen', { headers });
      if (response.status !== 304) {
        frameTag = response.headers.get('ETag') ?? '';
        const url = URL.createObjectURL(await response.blob());
        const previous = screenUrl;
        screenUrl = url;
        screen.src = url;
        screen.hidden = false;
        select('placeholder').hidden = true;
        if (previous) URL.revokeObjectURL(previous);
        await screen.decode();
      }
      const landscape = screen.naturalWidth > screen.naturalHeight;
      screen.classList.toggle('landscape', landscape);
      gestureHelp.textContent = landscape ? 'Turn the iPhone upright for touch controls.' : 'Tap or drag on the screen.';
      select('dimensions').textContent = `${screen.naturalWidth} × ${screen.naturalHeight}`;
      screenStatus.textContent = 'Live USB preview';
    } catch (error) {
      screenStatus.textContent = error.message;
      if (!screenUrl) select('placeholder').textContent = 'Waiting for the iPhone screen';
    } finally {
      setControls();
    }
  })();
  try { await frameInFlight; } finally { frameInFlight = null; }
}

function scheduleFrame() {
  clearTimeout(frameTimer);
  if (demo || paused || document.hidden || !ready) return;
  frameTimer = setTimeout(async () => {
    await readFrame();
    scheduleFrame();
  }, 450);
}

async function invoke(name, args = {}, label = '') {
  if (busy || !ready) return null;
  busy = true;
  setControls();
  clearTimeout(frameTimer);
  try {
    await frameInFlight;
    const response = await api('/api/action', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ name, arguments: args }),
    });
    const result = await response.json();
    const message = result.content?.find((block) => block.type === 'text')?.text;
    if (result.isError) throw new Error(message ?? 'The action did not complete.');
    if (label) log(label);
    if (recording && recordable.has(name)) {
      flowSteps.push({ step: {tool: name, ...args}, label: label || name });
      if (flowSteps.length === 20) recording = false;
      renderFlow();
    }
    if (demo) await readStatus();
    return result.structuredContent;
  } catch (error) {
    log(error.message, true);
    return null;
  } finally {
    busy = false;
    setControls();
    await readFrame();
    scheduleFrame();
  }
}

async function loadApps() {
  const result = await invoke('iphone_list_apps', { include_system: true });
  if (!result?.apps) return;
  const appList = select('apps');
  appList.replaceChildren();
  for (const entry of result.apps.sort((a, b) => a.name.localeCompare(b.name))) {
    const option = document.createElement('option');
    option.value = entry.bundle_id;
    option.label = entry.name;
    appList.append(option);
  }
}

for (const button of document.querySelectorAll('[data-button], [data-key], [data-demo-app]')) {
  button.addEventListener('click', () => {
    if (button.dataset.button) {
      invoke('iphone_press_button', { button: button.dataset.button }, button.textContent.trim());
    } else if (button.dataset.key) {
      invoke('iphone_press_key', { key: button.dataset.key }, button.textContent);
    } else {
      invoke('iphone_launch_app', { app: 'dev.iphoneharness.demo.' + button.dataset.demoApp }, 'Opened ' + button.dataset.demoApp);
    }
  });
}

select('load-apps').addEventListener('click', loadApps);
select('read').addEventListener('click', async () => {
  const result = await invoke('iphone_list_elements', { limit: 12 });
  if (result) log(result.items?.map((item) => item.text).join('  ·  ') || 'No text detected.');
});
select('launch').addEventListener('submit', (event) => {
  event.preventDefault();
  const app = select('app').value.trim();
  if (app) invoke('iphone_launch_app', { app }, 'Opened ' + app);
});
select('type').addEventListener('submit', async (event) => {
  event.preventDefault();
  const field = select('text');
  if (field.value && await invoke('iphone_type_text', { text: field.value }, 'Text sent to the focused field.')) {
    field.value = '';
  }
});

select('record-flow').addEventListener('click', () => {
  if (!recording) flowSteps.length = 0;
  recording = !recording;
  renderFlow();
});
select('screen-label').addEventListener('submit', (event) => {
  event.preventDefault();
  const text = select('expected-text').value.trim();
  if (text) invoke('iphone_tap_text', {text}, 'Tapped “' + text + '”');
});
select('expect-label').addEventListener('click', () => {
  const input = select('expected-text');
  if (!input.reportValidity()) return;
  const text = input.value.trim();
  if (text) invoke('iphone_wait_for', {text, timeout: 3}, 'Expect “' + text + '”');
});
select('run-flow').addEventListener('click', async () => {
  const steps = flowSteps.map(({ step }) => step);
  const result = await invoke('iphone_batch', {steps});
  if (result) log('Flow passed · ' + steps.length + ' steps');
});
select('download-flow').addEventListener('click', () => {
  const plan = JSON.stringify({steps: flowSteps.map(({ step }) => step)}, null, 2) + '\n';
  const url = URL.createObjectURL(new Blob([plan], {type: 'application/json'}));
  const link = document.createElement('a');
  link.href = url;
  link.download = 'iphone-flow.json';
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1_000);
});

function point(event) {
  const box = screen.getBoundingClientRect();
  const clamp = (value) => Math.max(0, Math.min(1, value));
  return { x: clamp((event.clientX - box.left) / box.width), y: clamp((event.clientY - box.top) / box.height) };
}

screen.addEventListener('pointerdown', (event) => {
  if (event.button !== 0 || !event.isPrimary || busy || paused || screen.classList.contains('landscape')) return;
  start = { point: point(event), x: event.clientX, y: event.clientY, time: performance.now() };
  screen.setPointerCapture(event.pointerId);
});
screen.addEventListener('pointercancel', () => { start = null; });
screen.addEventListener('pointerup', (event) => {
  if (!start || !event.isPrimary) return;
  const distance = Math.hypot(event.clientX - start.x, event.clientY - start.y);
  const duration = Math.round(performance.now() - start.time);
  if (distance < 6 && duration < 480) {
    invoke('iphone_tap', start.point, 'Tapped the screen.');
  } else {
    const to = distance < 6 ? start.point : point(event);
    invoke('iphone_gesture', {
      fingers: [{ from: start.point, to }],
      duration_ms: Math.max(80, Math.min(3000, duration)),
    }, distance < 6 ? 'Held a point.' : 'Dragged on the screen.');
  }
  start = null;
});

pause.addEventListener('click', async () => {
  paused = !paused;
  pause.textContent = paused ? 'Resume' : 'Pause';
  pause.setAttribute('aria-pressed', String(paused));
  screenStatus.textContent = paused ? 'Preview paused' : 'Resuming preview';
  if (paused) clearTimeout(frameTimer);
  else {
    await readFrame();
    scheduleFrame();
  }
});
save.addEventListener('click', () => {
  if (!screenUrl) return;
  const link = document.createElement('a');
  link.href = screenUrl;
  link.download = 'iphone-screen.png';
  link.click();
});
document.addEventListener('visibilitychange', scheduleFrame);
window.addEventListener('pagehide', () => { if (screenUrl) URL.revokeObjectURL(screenUrl); });

setControls();
(async () => {
  try {
    if (!session) throw new Error('Open the Studio link printed by iPhone Harness.');
    await readStatus();
    await readFrame();
    scheduleFrame();
    if (demo) await loadApps();
  } catch (error) {
    target.textContent = 'Unavailable';
    target.dataset.state = 'error';
    screenStatus.textContent = error.message;
    select('placeholder').textContent = error.message;
  }
})();
