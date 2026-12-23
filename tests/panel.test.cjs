// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// The panel's real TSX with controlled hooks, RPC calls and timers (DeckyKit-RS's frontend_harness.cjs).
const test = require('node:test');
const assert = require('node:assert/strict');
const { harness, all, find, findText, settle } = require('./frontend_harness.cjs');

/** The panel with runningApp as Steam's running game; answers are given as states and sent as { ok, state }.
 *  keep: more components left as elements; ui: more @decky/ui members (e.g. showModal). Calls go out through the
 *  shared write queue, a microtask after the action, hence the settle() before every answer. */
function panel(runningApp, { keep = [], ui = {} } = {}) {
  const steam = [];  // what the panel asked Steam to open, in order
  // Steam app types: 1 game, 4 tool (Ubisoft Connect Services, Proton...); apps not listed have no overview.
  const appTypes = { 1145360: 1, 1809540: 1, 4099820: 4, 1493710: 4, 588650: 1 };
  const names = { 588650: 'Dead Cells' };
  const h = harness({
    ui: {
      Router: { get MainRunningApp() { return runningApp; } },
      Navigation: { CloseSideMenus: () => steam.push('close menus'), Navigate: p => steam.push(`navigate ${p}`) },
      ...ui,
    },
    globals: {
      appStore: { GetAppOverviewByAppID: id => (id in appTypes ? { app_type: appTypes[id], display_name: names[id] } : null) },
      SteamClient: { URL: { ExecuteSteamURL: url => steam.push(`url ${url}`) } },
    },
    keep: ['Note', 'Content', ...keep],  // Content: the element definePlugin hands Decky, with its props
  });
  return { ...h, steam, answer: h.respond, respond: (name, state) => h.respond(name, { ok: true, state }) };
}

const base = {
  version: '0.1.0', home: '/home/deck', pinned: '2.1.0', lsfg: { ok: true, text: '', version: '2.1.0' }, managed: true, layer_gone: false,
  managed_version: '2.1.0', busy: '', error: '', lossless_scaling: { installed: true, dll: '/ls/lsfg-vk.dll' },
  rivals: [], config_error: '', allow_fp16: true, new_keys: true, lsfg4: true, own_dll: false, games: [], game: null,
};
const Q = { override_present_mode: true, preserve_swapchain_image_count: false, model: 'lsfg-3.1', hdr: 'off' };
const game = (settings = null, attached = null) => ({ ...base, game: {
  appid: 1809540, name: 'Nine Sols', ids: ['1809540'], running: true, settings, attached } });

test('frontend panel', async () => {
  // A running game without a profile: off; picking 2x saves the defaults for its ids at once.
  {
    const h = panel({ appid: '1809540', display_name: 'Nine Sols' });
    h.render();
    await settle();
    assert.deepEqual(h.calls[0].args, [1809540, 'Nine Sols']);
    h.respond('get_state', game());
    await settle();
    let tree = h.render();
    const fg = find(tree, 'DropdownItem', 'Frame generation');
    assert.equal(fg.props.selectedOption, 1);
    assert.equal(find(tree, 'SliderField'), undefined, 'no tuning while off');
    fg.props.onChange({ data: 2 });
    tree = h.render();
    assert.equal(find(tree, 'DropdownItem', 'Frame generation').props.selectedOption, 2, 'shown before the backend answers');
    h.fire();
    await settle();
    const saved = h.calls.find(c => c.name === 'set_profile');
    assert.deepEqual(saved.args, [['1809540'], 'Nine Sols', { multiplier: 2, flow_scale: 1, performance_mode: true, ...Q }, 1809540, 'Nine Sols']);
    h.respond('set_profile', game({ name: 'Nine Sols', ids: ['1809540'], multiplier: 2, flow_scale: 1, performance_mode: true, ...Q }));
    await settle();
    tree = h.render();
    assert.match(find(tree, 'Field', 'Status').props.description, /Restart the game/);
    // a game still starting (Proton, a launcher) is not told to restart
    const starting = game({ name: 'Nine Sols', ids: ['1809540'], multiplier: 2, flow_scale: 1, performance_mode: true, ...Q });
    starting.game.starting = true;
    const late = panel({ appid: 1809540, display_name: 'Nine Sols' });
    late.render();
    await settle();
    late.respond('get_state', starting);
    await settle();
    assert.match(find(late.render(), 'Field', 'Status').props.description, /^Waiting for lsfg-vk/);
  }

  // Slider steps are saved once, after the user stops moving it; attached status names how lsfg-vk found the game.
  {
    const h = panel({ appid: 1809540, display_name: 'Nine Sols' });
    h.render();
    await settle();
    const on = { name: 'Nine Sols', ids: ['1809540'], multiplier: 3, flow_scale: 1, performance_mode: true, ...Q };
    h.respond('get_state', game(on, { profile: 'Nine Sols', via: 'Steam App ID' }));
    await settle();
    let tree = h.render();
    assert.match(find(tree, 'Field', 'Status').props.description, /^On: .*Steam App ID/);
    for (const v of [95, 90, 85]) { find(h.render(), 'SliderField').props.onChange(v); }
    assert.equal(find(h.render(), 'SliderField').props.value, 85);
    h.fire();
    await settle();
    const saves = h.calls.filter(c => c.name === 'set_profile');
    assert.equal(saves.length, 1);
    assert.deepEqual(saves[0].args, [['1809540'], 'Nine Sols', { multiplier: 3, flow_scale: 0.85, performance_mode: true, ...Q }, 1809540, 'Nine Sols']);
  }

  // Closing the menu while the slider is still settling sends the change instead of dropping it.
  {
    const h = panel({ appid: 1809540, display_name: 'Nine Sols' });
    h.render();
    await settle();
    const on = { name: 'Nine Sols', ids: ['1809540'], multiplier: 2, flow_scale: 1, performance_mode: true, ...Q };
    h.respond('get_state', game(on, { profile: 'Nine Sols', via: 'Steam App ID' }));
    await settle();
    find(h.render(), 'SliderField').props.onChange(70);
    assert.ok(!h.calls.some(c => c.name === 'set_profile'), 'still waiting for the slider to settle');
    h.unmount();
    await settle();
    assert.deepEqual(h.calls.find(c => c.name === 'set_profile').args,
      [['1809540'], 'Nine Sols', { multiplier: 2, flow_scale: 0.7, performance_mode: true, ...Q }, 1809540, 'Nine Sols']);
  }

  // A save the backend rejects does not leave the unsaved value on screen; the real state is fetched instead.
  // An answer to an older change of a game never wipes a newer one still on its way.
  {
    const h = panel({ appid: 1809540, display_name: 'Nine Sols' });
    h.render();
    await settle();
    const two = { name: 'Nine Sols', ids: ['1809540'], multiplier: 2, flow_scale: 1, performance_mode: true, ...Q };
    h.respond('get_state', game(two, { profile: 'Nine Sols', via: 'Steam App ID' }));
    await settle();
    find(h.render(), 'DropdownItem', 'Frame generation').props.onChange({ data: 4 });
    h.fire();
    await settle();
    h.fail('set_profile');
    await settle();
    assert.equal(find(h.render(), 'DropdownItem', 'Frame generation').props.selectedOption, 2, 'back to what is saved');
    assert.ok(h.calls.some(c => c.name === 'get_state' && !c.settled), 'and the state is asked for at once');
    find(h.render(), 'DropdownItem', 'Frame generation').props.onChange({ data: 3 });
    h.fire();
    await settle();
    find(h.render(), 'SliderField').props.onChange(60);  // a newer change, not sent yet
    h.respond('set_profile', game({ ...two, multiplier: 3 }, { profile: 'Nine Sols', via: 'Steam App ID' }));
    await settle();
    assert.equal(find(h.render(), 'SliderField').props.value, 60, 'the newer change stays on screen');
  }

  // A poll that started before a change cannot put the old value back, and polls never stack up.
  {
    const h = panel({ appid: 1809540, display_name: 'Nine Sols' });
    h.render();
    await settle();
    const two = { name: 'Nine Sols', ids: ['1809540'], multiplier: 2, flow_scale: 1, performance_mode: true, ...Q };
    h.respond('get_state', game(two, { profile: 'Nine Sols', via: 'Steam App ID' }));
    await settle();
    h.render();
    h.tick();
    h.tick();
    await settle();
    assert.equal(h.calls.filter(c => c.name === 'get_state' && !c.settled).length, 1, 'one poll at a time');
    find(h.render(), 'DropdownItem', 'Frame generation').props.onChange({ data: 3 });
    h.fire();
    await settle();
    h.respond('set_profile', game({ ...two, multiplier: 3 }, { profile: 'Nine Sols', via: 'Steam App ID' }));
    await settle();
    h.respond('get_state', game(two, { profile: 'Nine Sols', via: 'Steam App ID' }));  // the late, outdated poll
    await settle();
    assert.equal(find(h.render(), 'DropdownItem', 'Frame generation').props.selectedOption, 3);
    h.tick();
    await settle();
    assert.equal(h.calls.filter(c => c.name === 'get_state' && !c.settled).length, 1, 'polling goes on afterwards');
    // Closed and opened again while that poll is still running: the new panel waits for it, not for the next poll,
    // and shows nothing of the old panel's state before it answers.
    h.remount();
    await settle();
    assert.equal(h.calls.filter(c => c.name === 'get_state' && !c.settled).length, 1, 'no second request');
    assert.ok(find(h.render(), 'Spinner'));
    h.respond('get_state', game({ ...two, multiplier: 3 }, { profile: 'Nine Sols', via: 'Steam App ID' }));
    await settle();
    assert.equal(find(h.render(), 'DropdownItem', 'Frame generation').props.selectedOption, 3, 'no 5 s spinner');
  }

  // Multipliers up to 8x; compatibility options are folded away and keep every other setting; FP16 is global.
  {
    const h = panel({ appid: 1809540, display_name: 'Nine Sols' });
    h.render();
    await settle();
    const on = { name: 'Nine Sols', ids: ['1809540'], multiplier: 2, flow_scale: 0.8, performance_mode: false, ...Q };
    h.respond('get_state', game(on, { profile: 'Nine Sols', via: 'Steam App ID' }));
    await settle();
    let tree = h.render();
    assert.deepEqual(Array.from(find(tree, 'DropdownItem', 'Frame generation').props.rgOptions, o => o.label),
      ['Off', '2×', '3×', '4×', '5×', '6×', '7×', '8×']);
    assert.equal(find(tree, 'ToggleField', 'Force V-Sync'), undefined, 'compatibility options start folded');
    all(tree).find(n => n.type === 'ButtonItem' && n.props.children === 'Compatibility options').props.onClick();
    tree = h.render();
    assert.equal(find(tree, 'ToggleField', 'Force V-Sync').props.checked, true);
    find(tree, 'ToggleField', "Keep the game's buffer count").props.onChange(true);
    h.fire();
    await settle();
    assert.deepEqual(h.calls.find(c => c.name === 'set_profile').args, [['1809540'], 'Nine Sols',
      { multiplier: 2, flow_scale: 0.8, performance_mode: false, ...Q, preserve_swapchain_image_count: true }, 1809540, 'Nine Sols'], 'only the changed key differs; no name or ids inside');
    h.respond('set_profile', game(on));
    await settle();
    find(h.render(), 'ToggleField', 'Half precision (FP16)').props.onChange(false);
    await settle();
    assert.deepEqual(h.calls.find(c => c.name === 'set_fp16').args, [false, 1809540, 'Nine Sols']);
  }

  // Model and HDR, for an lsfg-vk that has them. LSFG 4.0 is offered only when Lossless Scaling has it, and performance
  // mode, which it does not have, keeps its value.
  {
    const on = { name: 'Nine Sols', ids: ['1809540'], multiplier: 3, flow_scale: 1, performance_mode: true, ...Q };
    const shown = async (settings, state) => {
      const h = panel({ appid: 1809540, display_name: 'Nine Sols' });
      h.render();
      await settle();
      h.respond('get_state', { ...game({ ...on, ...settings }), ...state });
      await settle();
      assert.equal(find(h.render(), 'DropdownItem', 'HDR'), undefined, 'HDR is one of the compatibility options');
      all(h.render()).find(n => n.type === 'ButtonItem' && n.props.children === 'Compatibility options').props.onClick();
      const tree = h.render();
      return { h, model: find(tree, 'DropdownItem', 'Model')?.props, hdr: find(tree, 'DropdownItem', 'HDR')?.props,
        performance: find(tree, 'ToggleField', 'Performance mode').props };
    };
    const labels = props => Array.from(props.rgOptions, o => o.label);
    const off = props => !!props.disabled;

    let { h, model, hdr, performance } = await shown();
    assert.deepEqual([labels(model), model.selectedOption, off(model)], [['LSFG 3.1', 'LSFG 4.0'], 'lsfg-3.1', false]);
    assert.deepEqual([labels(hdr), hdr.selectedOption], [['Off', 'scRGB', 'HDR10'], 'off']);
    assert.match(hdr.description, /^Use only if an HDR game has problems/);
    model.onChange({ data: 'lsfg-4.0' });
    performance = find(h.render(), 'ToggleField', 'Performance mode').props;
    assert.deepEqual([off(performance), performance.checked], [true, true], 'off limits at once, its value kept');
    assert.match(performance.description, /no performance mode/);
    find(h.render(), 'DropdownItem', 'HDR').props.onChange({ data: 'hdr10' });
    h.fire();
    await settle();
    h.respond('set_profile', game({ ...on, model: 'lsfg-4.0' }));  // one write at a time
    await settle();
    assert.deepEqual(h.calls.findLast(c => c.name === 'set_profile').args[2],
      { multiplier: 3, flow_scale: 1, performance_mode: true, ...Q, model: 'lsfg-4.0', hdr: 'hdr10' });

    ({ model, performance } = await shown({}, { lsfg4: false }));
    assert.deepEqual([off(model), off(performance)], [true, false]);
    assert.match(model.description, /^LSFG 4\.0 is not in your Lossless Scaling files\. In Steam, .*Betas/);
    ({ model, performance } = await shown({ model: 'lsfg-4.0' }, { lsfg4: false }));
    assert.deepEqual([off(model), off(performance)], [false, false], 'the game runs on 3.1, which can also be chosen');
    assert.match(model.description, /^This game uses LSFG 3\.1 for now: LSFG 4\.0 is not in/);

    ({ hdr } = await shown({ hdr: 'custom' }));
    assert.deepEqual([labels(hdr).at(-1), hdr.selectedOption], ['Custom', 'custom']);
    ({ model, hdr } = await shown({}, { new_keys: false, lsfg4: false }));
    assert.deepEqual([model, hdr], [undefined, undefined], 'lsfg-vk 2.0 has neither');
  }

  // Games list: collapsed at first; expanded it is alphabetical without the running game. A switch turned on
  // prepares the game at 1× (the multiplier is chosen in the game), turned off it removes the game's profile.
  {
    const h = panel({ appid: 1809540, display_name: 'Nine Sols' });
    h.render();
    await settle();
    const tuned = { name: 'Hades', ids: ['1145360'], multiplier: 3, flow_scale: 0.7, performance_mode: false, ...Q };
    const listed = { ...game(), games: [
      { appid: 2147483649, name: 'Shortcut', ids: ['2147483649', 'Game.exe'], settings: null },
      { appid: 1145360, name: 'Hades', ids: ['1145360'], settings: tuned },
      { appid: 1809540, name: 'Nine Sols', ids: ['1809540'], settings: null },
      { appid: 3, name: 'Ärger 10', ids: ['3'], settings: null },
      { appid: 4, name: 'Ärger 9', ids: ['4'], settings: null },
      { appid: 4099820, name: 'Ubisoft Connect Services', ids: ['4099820'], settings: null },
      { appid: 0, name: 'genshin', ids: ['GenshinImpact.exe'], settings: { ...tuned, multiplier: 1, name: 'genshin', ids: ['GenshinImpact.exe'] } }] };
    h.respond('get_state', listed);
    await settle();
    let tree = h.render();
    const toggles = t => all(t).filter(n => n.type === 'ToggleField' && n.props.label !== 'Half precision (FP16)').map(n => n.props.label);
    const expand = all(tree).find(n => n.type === 'ButtonItem' && String(n.props.children).startsWith('Show games'));
    assert.equal(expand.props.children, 'Show games (2 on)');
    assert.deepEqual(toggles(tree), [], 'collapsed by default');
    assert.match(expand.props.description, /^A game you turn on starts at 2×\./);
    expand.props.onClick();
    tree = h.render();
    assert.match(all(tree).find(n => n.props?.children === 'Hide games').props.description, /^Off forgets the game's settings\./);
    assert.deepEqual(toggles(tree), ['Ärger 9', 'Ärger 10', 'genshin', 'Hades', 'Shortcut'],
      'alphabetical, running game on top only, Steam tools (Ubisoft Connect Services) left out');
    assert.equal(find(tree, 'ToggleField', 'Hades').props.description, '3× frame generation');
    assert.equal(find(tree, 'ToggleField', 'genshin').props.description, 'Ready. Choose 2× or more in this menu while the game runs.');
    assert.equal(find(tree, 'ToggleField', 'genshin').props.checked, true, 'a game at 1×, such as one 1.1.0 turned on, stays so');
    assert.equal(find(tree, 'ToggleField', 'Shortcut').props.checked, false);
    find(tree, 'ToggleField', 'Shortcut').props.onChange(true);
    assert.equal(find(h.render(), 'ToggleField', 'Shortcut').props.checked, true, 'shown before the backend answers');
    assert.equal(find(h.render(), 'ToggleField', 'Shortcut').props.description, '2× frame generation');
    find(h.render(), 'ToggleField', 'Hades').props.onChange(false);
    h.fire();
    await settle();
    assert.deepEqual(h.calls.find(c => c.name === 'set_profile').args,
      [['2147483649', 'Game.exe'], 'Shortcut', { multiplier: 2, flow_scale: 1, performance_mode: true, ...Q }, 1809540, 'Nine Sols'], 'both switches saved, neither swallowed');
    assert.equal(h.calls.filter(c => c.name === 'set_profile').length, 1, 'games with settings are not written');
    assert.ok(!h.calls.some(c => c.name === 'remove_profile'), 'one change at a time, in the order they were made');
    h.respond('set_profile', listed);
    await settle();
    assert.deepEqual(h.calls.find(c => c.name === 'remove_profile').args, [['1145360'], 1809540, 'Nine Sols']);
    assert.equal(find(h.render(), 'ToggleField', 'Hades').props.checked, false);
  }

  // No game: a hint, the games list, and the install button when lsfg-vk is missing.
  {
    const h = panel(undefined);
    h.render();
    await settle();
    assert.deepEqual(h.calls[0].args, [0, '']);
    h.respond('get_state', { ...base, lsfg: null, managed: false, lossless_scaling: { installed: true, dll: '' },
      games: [{ appid: 0, name: 'Genshin', ids: ['GenshinImpact.exe'], settings: null }] });
    await settle();
    let tree = h.render();
    assert.match(find(tree, 'Field', 'No game running').props.description, /^Turn a game on under Games before you start it\./);
    all(tree).find(n => n.type === 'ButtonItem' && String(n.props.children).startsWith('Show games')).props.onClick();
    tree = h.render();
    assert.equal(find(tree, 'ToggleField', 'Genshin').props.disabled, true, 'nothing to change until lsfg-vk is installed');
    const install = all(tree).find(n => n.type === 'ButtonItem');
    assert.equal(install.props.children, 'Install lsfg-vk 2.1.0');
    assert.ok(all(tree).some(n => n.type?.name === 'Note' && String(n.props.children).includes('Betas')), 'wrong Steam branch is explained');
    all(tree).find(n => n.type === 'ButtonItem' && n.props.children === 'Open Lossless Scaling in the library').props.onClick();
    assert.deepEqual(h.steam, ['close menus', 'navigate /library/app/993090'], 'to its page, where Properties → Betas is');
    install.props.onClick();
    await settle();
    assert.ok(h.calls.some(c => c.name === 'install_lsfg'));
  }

  // Lossless Scaling not installed: its store page is one press away.
  {
    const h = panel(undefined);
    h.render();
    await settle();
    h.respond('get_state', { ...base, lossless_scaling: { installed: false, dll: '' } });
    await settle();
    const tree = h.render();
    assert.equal(all(tree).find(n => n.type === 'ButtonItem' && n.props.children === 'Open Lossless Scaling in the library'), undefined);
    all(tree).find(n => n.type === 'ButtonItem' && n.props.children === 'Open in the Steam Store').props.onClick();
    assert.deepEqual(h.steam, ['close menus', 'url steam://store/993090']);
  }

  // The first state cannot be read: a spinner until then; after, "DeckyLS unavailable", the reason and Try again,
  // with the plugin's updater under it. The next poll still tries again.
  {
    const h = panel(undefined);
    const updates = h.exports.default().content.props.updates;
    h.render({ updates });
    await settle();
    assert.ok(find(h.render({ updates }), 'Spinner'), 'never an empty panel while loading');
    h.answer('get_state', { ok: false, error: 'Unexpected error: library gone. Details are in the Decky log.' });
    await settle();
    let tree = h.render({ updates });
    const why = find(tree, 'Field', 'DeckyLS unavailable').props.description;
    assert.match(why.props.children, /^Unexpected error: library gone/);
    assert.equal(find(tree, 'Spinner'), undefined);
    assert.ok(find(tree, 'Field', 'Installed version 0.0.0-test'), 'a broken plugin can still be updated');
    all(tree).find(n => n.type === 'ButtonItem' && n.props.children === 'Try again').props.onClick();
    await settle();
    h.fail('get_state');  // the backend is gone altogether
    await settle();
    assert.equal(find(h.render({ updates }), 'Field', 'DeckyLS unavailable').props.description.props.children, 'backend gone');
    h.tick();
    await settle();
    h.respond('get_state', base);
    await settle();
    tree = h.render({ updates });
    assert.ok(find(tree, 'Field', 'No game running'), 'a later poll that works shows the panel');
    assert.equal(find(tree, 'Field', 'DeckyLS unavailable'), undefined);
  }

  // A poll that fails after a state keeps the values on screen and says how old they are, until one works again.
  {
    const h = panel(undefined);
    h.render();
    await settle();
    h.respond('get_state', base);
    await settle();
    h.render();
    h.advance(5000);
    await settle();
    h.fail('get_state');
    await settle();
    let tree = h.render();
    assert.equal(find(tree, 'Field', 'Last read 5s ago · Retrying…').props.description, 'backend gone');
    assert.ok(find(tree, 'Field', 'No game running'), 'the last state stays');
    h.advance(5000);
    await settle();
    h.respond('get_state', base);
    await settle();
    assert.equal(findText(h.render(), 'Last read'), undefined);
  }

  // Removing lsfg-vk deletes files: it asks first, with Steam's warning, and the outcome is a toast.
  {
    const modals = [];
    const h = panel(undefined, { ui: { showModal: m => modals.push(m) } });
    h.render();
    await settle();
    h.respond('get_state', base);
    await settle();
    const tree = h.render();
    assert.equal(find(tree, 'Field', 'Version 2.1.0').props.description, 'Healthy.', 'lsfg-vk stays on the main page');
    const remove = all(tree).find(n => n.type === 'ButtonItem' && n.props.children === 'Remove lsfg-vk');
    assert.match(remove.props.description, /before you uninstall DeckyLS/);
    remove.props.onClick();
    assert.ok(!h.calls.some(c => c.name === 'remove_lsfg'), 'nothing removed before the answer');
    const [modal] = modals;
    assert.deepEqual([modal.type, modal.props.strTitle, modal.props.strOKButtonText, modal.props.strCancelButtonText,
      modal.props.bDestructiveWarning], ['ConfirmModal', 'Remove lsfg-vk?', 'Remove', 'Cancel', true]);
    assert.match(modal.props.strDescription, /Your game settings stay\.$/);
    modal.props.onCancel?.();
    assert.ok(!h.calls.some(c => c.name === 'remove_lsfg'), 'Cancel removes nothing');
    modal.props.onOK();
    await settle();
    h.answer('remove_lsfg', { ok: false, error: 'Could not remove lsfg-vk: Permission denied', state: { ...base,
      error: 'Could not remove lsfg-vk: Permission denied' } });
    await settle();
    assert.deepEqual(h.toasts.map(t => t.body), ['Could not remove lsfg-vk: Permission denied'], 'a failure is a toast too');
    h.toasts.length = 0;
    all(h.render()).find(n => n.type === 'ButtonItem' && n.props.children === 'Remove lsfg-vk').props.onClick();
    modals.at(-1).props.onOK();
    await settle();
    h.respond('remove_lsfg', { ...base, lsfg: null, managed: false, managed_version: '' });
    await settle();
    assert.deepEqual(h.toasts.map(t => [t.title, t.body]), [['DeckyLS', 'lsfg-vk was removed. Your game settings stay.']]);
    assert.ok(find(h.render(), 'Field', 'Not installed'));
  }

  // A config file DeckyLS cannot use (an older plugin's lsfg-vk 1 file) has its fix right under the message.
  {
    const modals = [];
    const h = panel(undefined, { ui: { showModal: m => modals.push(m) } });
    h.render();
    await settle();
    const broken = '~/.config/lsfg-vk/conf.toml is not an lsfg-vk 2 configuration (version = 1).';
    h.respond('get_state', { ...base, config_error: broken });
    await settle();
    const reset = () => all(h.render()).find(n => n.type === 'ButtonItem' && n.props.children === 'Reset config file');
    assert.ok(findText(h.render(), broken));
    reset().props.onClick();
    assert.deepEqual([modals[0].props.strTitle, modals[0].props.strOKButtonText, modals[0].props.bDestructiveWarning],
      ['Reset the config file?', 'Reset', true]);
    assert.match(modals[0].props.strDescription, /conf\.toml\.bak-deckyls, or with a number at the end/);
    assert.ok(!h.calls.some(c => c.name === 'reset_config'), 'nothing replaced before the answer');
    modals[0].props.onOK();
    await settle();
    h.respond('reset_config', base);
    await settle();
    assert.deepEqual(h.toasts.map(t => t.body), ['Started a new config file. The old one is kept next to it.']);
    assert.equal(reset(), undefined, 'the button goes with the problem');
  }

  // About is the last row and opens a page: version, author, credits, and the plugin's updater at the very bottom.
  // B (or ‹ DeckyLS) goes back, and the D-pad returns to the About row.
  {
    const h = panel(undefined, { keep: ['SectionLink', 'PageHeader'] });
    const plugin = h.exports.default();
    const updates = plugin.content.props.updates;
    h.render({ updates });
    await settle();
    h.respond('get_state', base);
    await settle();
    let tree = h.render({ updates });
    const sections = all(tree).filter(n => n.type === 'PanelSection');
    const link = all(sections.at(-1)).find(n => n.type?.name === 'SectionLink');
    assert.deepEqual([link.props.title, link.props.description, link.props.focus], ['About', 'Version 0.1.0 · updates', false]);
    link.props.onOpen();
    tree = h.render({ updates });
    const header = all(tree).find(n => n.type?.name === 'PageHeader');
    assert.deepEqual([header.props.title, header.props.back, header.props.focus], ['About', 'DeckyLS', true]);
    assert.match(find(tree, 'Field', 'Version 0.1.0').props.description, /^Lossless Scaling frame generation/);
    assert.ok(findText(tree, 'Rayek · GPL-3.0-or-later · github.com/Rayekkk/DeckyLS'));
    assert.match(find(tree, 'Field', 'lsfg-vk').props.description, /PancakeTAS · CC BY-NC-ND 4\.0/);
    assert.match(find(tree, 'Field', 'Lossless Scaling').props.description, /^By THS/);
    assert.equal(all(tree).find(n => n.type === 'ButtonItem' && /lsfg-vk/.test(n.props.children)), undefined,
      'installing and removing lsfg-vk are not in About');
    assert.equal(all(tree).filter(n => n.type === 'PanelSection').at(-1).props.title, 'Updates');
    assert.equal(find(tree, 'Field', 'Installed version 0.1.0').props.description, 'Checked automatically once a day.');

    h.answer('check_for_updates', { ok: false });  // the main page's own check
    await settle();
    tree = h.render({ updates });
    all(tree).find(n => n.type === 'ButtonItem' && n.props.children === 'Check for updates').props.onClick();
    assert.deepEqual(h.calls.at(-1).args, ['stable']);
    h.answer('check_for_updates', { ok: true, current_version: '0.1.0', latest_version: '0.6.0', update_available: true,
      download_available: true, asset_name: 'DeckyLS-0.6.0.zip', size: 1048576 });
    await settle();
    tree = h.render({ updates });
    assert.equal(find(tree, 'Field', 'Update available').props.description, 'Version 0.6.0 (1.0 MB).');
    all(tree).find(n => n.type === 'ButtonItem' && n.props.children === 'Update to 0.6.0').props.onClick();
    assert.deepEqual(h.calls.at(-1).args, ['0.6.0', 'stable']);
    h.answer('perform_update', { ok: true, path: '/home/deck/Downloads/DeckyLS-0.6.0.zip', plugin: 'X', version: '0.6.0', sha256: 'x' });
    await settle();
    tree = h.render({ updates });
    assert.ok(find(tree, 'Field', '0.6.0 downloaded'));
    assert.ok(all(tree).some(n => [].concat(n.props?.children ?? []).join('') === 'Saved to ~/Downloads/DeckyLS-0.6.0.zip.'),
      'the path without the user name');

    find(tree, 'Focusable').props.onCancelButton({ preventDefault() {}, stopPropagation() {} });
    tree = h.render({ updates });
    assert.equal(all(tree).find(n => n.type?.name === 'SectionLink').props.focus, true, 'back on the About row');
    const asked = h.calls.length;
    plugin.onDismount();
    await updates.run('check');
    assert.equal(h.calls.length, asked, 'an unloaded plugin sends nothing');
  }

  // The update channel chosen in About goes with every check and download.
  {
    const h = panel();
    const updates = h.exports.default().content.props.updates;
    const newer = latest_version => ({ ok: true, current_version: '0.1.0', latest_version, update_available: true, download_available: true });
    const args = name => h.calls.filter(c => c.name === name).map(c => c.args);
    const update = version => all(h.render({ updates })).find(n => n.type === 'ButtonItem' && n.props.children === `Update to ${version}`).props.onClick();
    h.render({ updates });
    await settle();
    h.respond('get_state', base);
    h.answer('check_for_updates', newer('0.6.0'));
    await settle();
    find(h.render({ updates }), 'Field', 'About').props.onActivate();
    update('0.6.0');
    h.answer('perform_update', { ok: false, error: 'The disk is full.' });
    await settle();
    find(h.render({ updates }), 'DropdownItem', 'Update channel').props.onChange({ data: 'beta' });
    h.answer('check_for_updates', newer('0.7.0-pre.1'));
    await settle();
    update('0.7.0-pre.1');
    assert.deepEqual(args('check_for_updates'), [['stable'], ['beta']]);
    assert.deepEqual(args('perform_update'), [['0.6.0', 'stable'], ['0.7.0-pre.1', 'beta']]);
  }

  // What the panel says about lsfg-vk itself and about other tools' part in it.
  {
    const shown = async state => {
      const h = panel({ appid: 1809540, display_name: 'Nine Sols' });
      h.render();
      await settle();
      h.respond('get_state', state);
      await settle();
      return { h, tree: h.render() };
    };
    const button = (tree, text) => all(tree).find(n => n.type === 'ButtonItem' && n.props.children === text);
    const text = children => [children].flat().join('');

    const on = { name: 'Nine Sols', ids: ['1809540'], multiplier: 2, flow_scale: 1, performance_mode: true, ...Q };
    let { tree } = await shown(game(on, { profile: 'Theirs', via: 'executable' }));
    assert.equal(find(tree, 'Field', 'Status').props.description, 'lsfg-vk uses the profile "Theirs" for this game.');
    assert.equal(button(tree, 'Update lsfg-vk to 2.1.0'), undefined, 'the pinned version is installed');

    // a restart is only asked for when it can help; a game that still has a removed lsfg-vk loaded stays On
    const gone = { layer_gone: true };
    const no = { lsfg: null }, noFiles = { lossless_scaling: { installed: true, dll: '' } };
    const joined = { profile: 'Nine Sols', via: 'Steam App ID' };
    for (const [missing, attached, starting, says] of [
      [{}, null, false, /^Restart the game .*after a restart, .*OpenGL games and Flatpak apps are not supported\.$/],
      [no, null, false, /^lsfg-vk is not installed\./], [no, null, true, /^lsfg-vk is not installed\./],
      [{ ...no, ...noFiles }, null, false, /^lsfg-vk is not installed\./],
      [noFiles, null, false, /^Lossless Scaling's files .* are missing\./],
      [noFiles, null, true, /^Lossless Scaling's files .* are missing\./],
      [{ ...noFiles, own_dll: true }, null, false, /^Restart the game /], [{ ...noFiles, own_dll: true }, null, true, /^Waiting /],
      [{ ...no, ...noFiles }, joined, false, /^On: /],
      [gone, null, false, /^Some of lsfg-vk's files are missing\. Close the game, install lsfg-vk again below/],
      [gone, joined, false, /^On: /],
    ]) {
      const running = game(on, attached);
      ({ tree } = await shown({ ...running, ...missing, game: { ...running.game, starting } }));
      assert.match(find(tree, 'Field', 'Status').props.description, says);
    }
    // Steam's log could not be read: nothing is known, so no restart is asked for
    for (const [starting, says] of [[false, /^Steam's log cannot be read, so DeckyLS cannot tell/], [true, /^Waiting /]]) {
      const running = game(on);
      ({ tree } = await shown({ ...running, game: { ...running.game, starting, log_unread: true } }));
      assert.match(find(tree, 'Field', 'Status').props.description, says);
    }
    ({ tree } = await shown({ ...game({ ...on, multiplier: 1 }), ...no }));
    assert.equal(find(tree, 'Field', 'Status').props.description, 'Off.');

    ({ tree } = await shown({ ...base, rivals: ['decky-lsfg-vk', 'MAKO'] }));
    assert.ok(all(tree).some(n => n.type?.name === 'Note' && /decky-lsfg-vk, MAKO.*only one/.test(text(n.props.children))));

    // not DeckyLS's installation: nothing to update or remove, and its problem is shown as lsfg-vk words it
    ({ tree } = await shown({ ...base, managed: false, managed_version: '', lsfg: { ok: false, text: 'Layer missing.', version: '2.0.1' } }));
    assert.equal(find(tree, 'Field', 'Version 2.0.1').props.description, 'Installed by something else. Layer missing.');
    assert.equal(button(tree, 'Remove lsfg-vk'), undefined);
    assert.equal(button(tree, 'Update lsfg-vk to 2.1.0'), undefined);

    const old = await shown({ ...base, managed_version: '1.9.0' });
    button(old.tree, 'Update lsfg-vk to 2.1.0').props.onClick();
    await settle();
    assert.ok(old.h.calls.some(c => c.name === 'install_lsfg'));
    assert.equal(button(old.h.render(), 'Remove lsfg-vk').props.disabled, true, 'not while it is being installed');
    ({ tree } = await shown({ ...game(on), managed_version: '2.0.0' }));
    const update = button(tree, 'Update lsfg-vk to 2.1.0').props;
    assert.deepEqual([update.disabled, update.description], [true, 'Close the game first.']);
    // an older release unpacked over DeckyLS's, and a version lsfg-vk itself could not tell
    ({ tree } = await shown({ ...base, lsfg: { ok: true, text: '', version: '2.0.0' } }));
    assert.ok(button(tree, 'Update lsfg-vk to 2.1.0'));
    // a newer one is not taken back, and one cut short is finished
    for (const [managed_version, version, offered] of [['2.1.0', '2.2.0', false], ['2.0.0', '2.10.0', false],
      ['2.2.0', '', false], ['', '2.0.0', true], ['', '2.1.0', true], ['', '', true]]) {
      ({ tree } = await shown({ ...base, managed_version, lsfg: { ok: true, text: '', version } }));
      assert.equal(!!button(tree, 'Update lsfg-vk to 2.1.0'), offered, `${managed_version} ${version}`);
    }
    ({ tree } = await shown({ ...base, lsfg: { ok: true, text: '', version: '' } }));
    assert.ok(find(tree, 'Field', 'Version 2.1.0'));
    assert.equal(button(tree, 'Update lsfg-vk to 2.1.0'), undefined);

    // the layer was deleted, though the health check still answers as before
    const again = await shown({ ...base, layer_gone: true });
    assert.equal(find(again.tree, 'Field', 'Version 2.1.0').props.description, 'Some of its files are missing.');
    button(again.tree, 'Install lsfg-vk 2.1.0 again').props.onClick();
    await settle();
    assert.ok(again.h.calls.some(c => c.name === 'install_lsfg'));
    ({ tree } = await shown({ ...game(on), layer_gone: true }));
    assert.deepEqual([button(tree, 'Install lsfg-vk 2.1.0 again').props.disabled, button(tree, 'Install lsfg-vk 2.1.0 again').props.description],
      [true, 'Close the game first.']);
    ({ tree } = await shown({ ...base, managed_version: '2.0.0', layer_gone: true }));
    assert.ok(button(tree, 'Update lsfg-vk to 2.1.0'), 'the update brings them back too');
    assert.equal(button(tree, 'Install lsfg-vk 2.1.0 again'), undefined);
    ({ tree } = await shown({ ...base, lsfg: null, layer_gone: true }));
    assert.ok(button(tree, 'Install lsfg-vk 2.1.0'), 'under Setup, only once');
    assert.equal(button(tree, 'Install lsfg-vk 2.1.0 again'), undefined);

    // nothing can be saved into a config file that cannot be used
    ({ tree } = await shown({ ...game(on), config_error: 'Unreadable.' }));
    for (const [type, label] of [['DropdownItem', 'Frame generation'], ['SliderField', 'Flow scale'],
      ['ToggleField', 'Performance mode'], ['ToggleField', 'Half precision (FP16)']]) {
      assert.equal(find(tree, type, label).props.disabled, true, label);
    }
  }

  // A refused change answers with the state, whose error stays on screen.
  {
    const h = panel({ appid: 1809540, display_name: 'Nine Sols' });
    h.render();
    await settle();
    h.respond('get_state', game());
    await settle();
    find(h.render(), 'ToggleField', 'Half precision (FP16)').props.onChange(false);
    await settle();
    h.answer('set_fp16', { ok: false, error: 'No.', state: { ...game(), error: 'No.' } });
    await settle();
    assert.ok(all(h.render()).some(n => n.type?.name === 'Note' && n.props.children === 'No.'));
    assert.deepEqual(h.toasts.map(t => [t.title, t.body]), [['DeckyLS', 'No.']], 'and a toast titled with the plugin');
    assert.ok(!h.calls.some(c => c.name === 'get_state' && !c.settled), 'the answer had the state, nothing to ask');
  }

  // A change that fails without a state (the backend is gone) says so in a toast and shows the real state again.
  {
    const h = panel({ appid: 1809540, display_name: 'Nine Sols' });
    h.render();
    await settle();
    h.respond('get_state', game());
    await settle();
    find(h.render(), 'DropdownItem', 'Frame generation').props.onChange({ data: 3 });
    h.fire();
    await settle();
    h.fail('set_profile');
    await settle();
    assert.deepEqual(h.toasts.map(t => [t.title, t.body]), [['DeckyLS', 'The change was not saved: backend gone.']]);
    h.respond('get_state', game());
    await settle();
    assert.equal(find(h.render(), 'DropdownItem', 'Frame generation').props.selectedOption, 1, 'not the unsaved 3×');
    find(h.render(), 'ToggleField', 'Half precision (FP16)').props.onChange(false);
    await settle();
    h.fail('set_fp16');
    await settle();
    assert.equal(h.toasts.length, 2, 'the same for the FP16 switch and the lsfg-vk buttons');
  }

});

const ON = { name: 'Nine Sols', ids: ['1809540'], multiplier: 2, flow_scale: 1, performance_mode: true, ...Q };
async function open(s, options) {
  const h = panel({ appid: 1809540, display_name: 'Nine Sols' }, options);
  h.render(); await settle();
  h.respond('get_state', s); await settle();
  const press = label => { all(h.render()).find(n => n.type === 'ButtonItem' && [].concat(n.props.children).join('').startsWith(label)).props.onClick(); };
  return { ...h, press };
}

test('a switch whose change was refused goes back to what is true', async () => {
  const before = { ...game(ON), games: [{ appid: 1145360, name: 'Hades', ids: ['1145360'], settings: null }] };
  for (const [label, call] of [['Performance mode', 'set_profile'], ['Force V-Sync', 'set_profile'],
    ["Keep the game's buffer count", 'set_profile'], ['Hades', 'set_profile'], ['Half precision (FP16)', 'set_fp16']]) {
    const h = await open(before);
    h.press('Compatibility options'); h.press('Show games');
    const shown = () => find(h.render(), 'ToggleField', label).props;
    const was = shown().checked;
    shown().onChange(!was); await settle();
    assert.equal(shown().checked, !was, `${label}: moves at once`);
    h.answer(call, { ok: false, error: 'No.', state: { ...before, error: 'No.' } }); await settle();
    assert.equal(shown().checked, was, label);
  }
});

test('a dropdown or a dialog, which unmount the panel, leave open what was open', async () => {
  const modals = [];
  const s = { ...game(ON), config_error: '', games: [{ appid: 1145360, name: 'Hades', ids: ['1145360'], settings: null }] };
  const h = await open(s, { ui: { showModal: m => modals.push(m) } });
  const reopen = async () => { h.unmount(); h.remount(); await settle(); h.respond('get_state', s); await settle(); return h.render(); };
  h.press('Compatibility options'); h.press('Show games');
  find(h.render(), 'DropdownItem', 'HDR').props.onMenuWillOpen(() => {});
  h.render();
  let tree = await reopen();
  assert.ok(find(tree, 'DropdownItem', 'HDR'), 'the compatibility options');
  assert.ok(find(tree, 'ToggleField', 'Hades'), 'the games');
  h.press('Remove lsfg-vk');
  tree = await reopen();
  modals[0].props.onCancel();
  assert.ok(find(tree, 'DropdownItem', 'HDR'));
  tree = await reopen();
  assert.equal(find(tree, 'DropdownItem', 'HDR'), undefined, 'the menu opened by the user starts anew');
  const { props } = h.exports.default().content;  // with the updater, whose channel is a dropdown
  h.render(props);
  find(h.render(props), 'Field', 'About').props.onActivate();
  find(h.render(props), 'DropdownItem', 'Update channel').props.onMenuWillOpen(() => {});
  h.render(props);
  h.remount(props); await settle(); h.respond('get_state', s); await settle();
  assert.ok(find(h.render(props), 'DropdownItem', 'Update channel'), 'About');
});

test('a game named only by its number in its file has its name from Steam', async () => {
  const s = { ...base, games: [
    { appid: 588650, name: 'appid_588650', ids: ['588650'], settings: null },
    { appid: 77, name: 'appid_77', ids: ['77'], settings: null }, { appid: 0, name: '', ids: ['x.exe'], settings: null },
    { appid: 1145360, name: 'Hades', ids: ['1145360'], settings: null }] };
  const h = await open(s);
  h.press('Show games');
  assert.deepEqual(all(h.render()).filter(n => n.type === 'ToggleField').map(n => n.props.label).slice(0, 4),
    ['appid_77', 'Dead Cells', 'Hades', 'x.exe'], 'in the order of the names shown; one Steam does not know keeps its own');
  find(h.render(), 'ToggleField', 'Dead Cells').props.onChange(true); await settle();
  assert.deepEqual(h.calls.find(c => c.name === 'set_profile').args.slice(0, 2), [['588650'], 'Dead Cells']);
});
