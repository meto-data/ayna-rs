const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');

function fixture() {
  let definition;
  let nextTimer = 0;
  const timers = new Map();
  const values = new Map();
  const context = {
    Module: { register: (_name, value) => { definition = value; } },
    Log: { info() {}, debug() {}, error() {} },
    localStorage: {
      setItem: (key, value) => values.set(key, value),
      removeItem: (key) => values.delete(key)
    },
    setTimeout: (callback) => { timers.set(++nextTimer, callback); return nextTimer; },
    clearTimeout: (id) => timers.delete(id)
  };
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,
    '../assets/magicmirror/modules/MMM-DEU-Auth/MMM-DEU-Auth.js'), 'utf8'), context);
  const notifications = [];
  const instance = Object.assign({}, definition, {
    config: definition.defaults,
    authenticated: false,
    qrDataUri: 'qr',
    hideCount: 0,
    hide() { this.hideCount++; },
    show() {}, updateDom() {},
    sendNotification(event) { notifications.push(event); }
  });
  return { instance, context, timers, notifications, values };
}

for (const event of ['AUTH_LOGOUT', 'SESSION_EXPIRED', 'STATUS_INIT']) {
  test(`success followed by ${event} cannot resurrect or hide the login screen`, () => {
    const { instance, timers, values } = fixture();
    instance.handleServerEvent({ event: 'AUTH_SUCCESS', student_name: 'Student' });
    assert.equal(instance.authenticated, true);
    assert.equal(timers.size, 1);
    instance.handleServerEvent({ event, authenticated: false, status: 'WAITING_DEBIS' });
    for (const callback of timers.values()) callback();
    assert.equal(instance.authenticated, false);
    assert.equal(instance.isTransitioning, false);
    assert.equal(instance.hideCount, 0);
    assert.equal(values.has('deu_authenticated'), false);
  });
}

test('success finishes the transition and keeps the active QR terminal visible', () => {
  const { instance, timers } = fixture();
  instance.handleServerEvent({ event: 'AUTH_SUCCESS' });
  instance.isTerminalPageActive = true;
  for (const callback of timers.values()) callback();
  assert.equal(instance.authenticated, true);
  assert.equal(instance.isTransitioning, false);
  assert.equal(instance.hideCount, 0);
});

test('repeated success replaces the earlier animation timer', () => {
  const { instance, timers } = fixture();
  instance.handleServerEvent({ event: 'AUTH_SUCCESS' });
  instance.handleServerEvent({ event: 'AUTH_SUCCESS' });
  assert.equal(timers.size, 1);
  for (const callback of timers.values()) callback();
  assert.equal(instance.hideCount, 1);
});

test('REST response started before logout cannot overwrite the newer event', async () => {
  const { instance, context } = fixture();
  let resolve;
  context.fetch = () => new Promise((done) => { resolve = done; });
  const pending = instance.fetchBridgeStatus();
  instance.handleServerEvent({ event: 'AUTH_LOGOUT' });
  resolve({ ok: true, json: async () => ({ authenticated: true, status: 'COMPLETED' }) });
  await pending;
  assert.equal(instance.authenticated, false);
  assert.equal(instance.status, 'WAITING_DEBIS');
  assert.equal(instance.hideCount, 0);
});

test('REST response started before successful login cannot log the mirror out', async () => {
  const { instance, context } = fixture();
  let resolve;
  context.fetch = () => new Promise((done) => { resolve = done; });
  const pending = instance.fetchBridgeStatus();
  instance.handleServerEvent({ event: 'AUTH_SUCCESS' });
  resolve({ ok: true, json: async () => ({ authenticated: false, status: 'WAITING_DEBIS' }) });
  await pending;
  assert.equal(instance.authenticated, true);
  assert.equal(instance.status, 'COMPLETED');
});
