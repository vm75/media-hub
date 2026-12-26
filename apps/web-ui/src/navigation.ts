import { traceUi } from './diagnostics';
import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type SetStateAction } from 'react';
import { isTv, showTvKeyboard } from './platform';

const selector = 'button:not(:disabled),a[href],summary,input:not(:disabled),select:not(:disabled),textarea:not(:disabled),[tabindex="0"]';
const axes: Record<string, [number, number]> = {
  ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1],
};
const textInputTypes = ['search', 'text', 'password', 'url', 'email', 'number', 'tel'];
const scrollable = 'main,.rail,.sidebar nav,.channel-list,.phone-queue,.browse-layout > .categories,.browse-layout > section,.live-layout > .categories,.live-preview,.catch-channels,.catchup-channel-rows,.guide,.settings-nav,.settings-main,.virtual-episode-rows';
const surface = () => document.querySelector('dialog[open], .player-overlay, .fixture-fullscreen, .tv-fullscreen') ?? document;
const controls = (root: ParentNode) => [...root.querySelectorAll<HTMLElement>(selector)].filter(element =>
  element.tabIndex >= 0 && !element.closest('[inert],details:not([open]) > :not(summary)') &&
  element.getClientRects().length && getComputedStyle(element).visibility === 'visible');
const identity = (element: HTMLElement) =>
  element.dataset.focusId || (element.getAttribute('aria-label') || element.getAttribute('href') || element.textContent?.trim());

function focus(element: HTMLElement, behavior: ScrollBehavior = 'instant', resolve = true) {
  if (resolve) element = directionalDestination?.(element) ?? element;
  element.focus({ preventScroll: true });
  element.scrollIntoView({ inline: 'nearest', block: 'nearest', behavior });
}

let directionalSelection = false;
let directionalOrigin: ReturnType<typeof captureFocus> | undefined;
export const isDirectionalSelection = () => directionalSelection;
export const selectionOrigin = () => directionalOrigin;
export const browseSelectionDelay = 200;
export const browseNowEvent = 'media-hub-browse-now';

export function deferBrowseRead(run: () => void, delay: number) {
  if (!delay) { run(); return () => {}; }
  let timer: number | undefined;
  const cancel = () => { window.clearTimeout(timer); window.removeEventListener(browseNowEvent, start); };
  const start = () => { cancel(); run(); };
  timer = window.setTimeout(start, delay);
  window.addEventListener(browseNowEvent, start);
  return cancel;
}

export function focusForDirection(element: HTMLElement, behavior: ScrollBehavior = 'instant') {
  element = directionalDestination?.(element) ?? element;
  directionalOrigin = element.matches('.sidebar nav a') ? captureFocus() : undefined;
  directionalSelection = true;
  try {
    focus(element, behavior, false);
    if (document.activeElement === element && element.dataset.navigation === 'select-on-focus' &&
        !element.matches('[aria-pressed="true"], [aria-current="page"], :disabled, [aria-disabled="true"]')) element.click();
  } finally { directionalSelection = false; directionalOrigin = undefined; }
}

function visualRows(elements: HTMLElement[]): HTMLElement[][] {
  const measured = elements.map(element => ({ element, rect: element.getBoundingClientRect() }));
  measured.sort((a, b) => a.rect.top - b.rect.top || a.rect.left - b.rect.left);
  const rows: { bottom: number; items: typeof measured }[] = [];
  for (const item of measured) {
    const last = rows.at(-1);
    if (last && item.rect.top < last.bottom - 4) {
      last.items.push(item);
      last.bottom = Math.max(last.bottom, item.rect.bottom);
    } else {
      rows.push({ bottom: item.rect.bottom, items: [item] });
    }
  }
  return rows.map(row => row.items.sort((a, b) => a.rect.left - b.rect.left).map(entry => entry.element));
}

function nearestByX(active: HTMLElement, row: HTMLElement[]): HTMLElement | undefined {
  if (row.length <= 1) return row[0];
  const source = active.getBoundingClientRect();
  const center = source.left + source.width / 2;
  let best = row[0];
  let bestDistance = Infinity;
  for (const candidate of row) {
    const rect = candidate.getBoundingClientRect();
    const distance = Math.abs(rect.left + rect.width / 2 - center);
    if (distance < bestDistance) {
      best = candidate;
      bestDistance = distance;
    }
  }
  return best;
}

function directionalTarget(active: HTMLElement, candidates: HTMLElement[], [dx, dy]: number[], sameRow = false) {
  const source = active.getBoundingClientRect();
  const x = source.x + source.width / 2;
  const y = source.y + source.height / 2;
  let best: HTMLElement | undefined;
  let bestScore = Infinity;
  for (const candidate of candidates) {
    if (candidate === active) continue;
    const target = candidate.getBoundingClientRect();
    if (sameRow && (target.bottom <= source.top || target.top >= source.bottom)) continue;
    const tx = target.x + target.width / 2 - x;
    const ty = target.y + target.height / 2 - y;
    const ahead = tx * dx + ty * dy;
    if (ahead <= 4) continue;
    const cross = Math.abs(tx * dy + ty * dx);
    const gap = dx
      ? Math.max(0, target.top - source.bottom, source.top - target.bottom)
      : Math.max(0, target.left - source.right, source.left - target.right);
    const score = ahead + cross * .65 + gap * 2.5;
    if (score < bestScore) {
      best = candidate;
      bestScore = score;
    }
  }
  return best;
}

// Keep repeated vertical movement inside the current collection.
function verticalCollection(active: HTMLElement) {
  if (active.hasAttribute('data-catchup-refresh')) return { scope: active, items: [active] };
  const catchChannels = active.closest('.catch-channels');
  if (catchChannels) {
    // Header controls are single-tap exits, never part of a held scroll.
    if (active.matches('[data-list-config]')) return { scope: active, items: [active] };
    if (active.matches('.row-main')) return { scope: catchChannels, items: controls(catchChannels).filter(item => item.matches('.row-main')) };
  }
  if (active.closest('dialog[open], .player-overlay, .fixture-fullscreen, .tv-fullscreen, [data-browse-toolbar], .season-actions')) return;
  const grid = active.closest('.poster-grid');
  if (grid && active.matches('.card-link')) return { scope: grid, items: controls(grid).filter(item => item.matches('.card-link')) };
  const row = active.closest('.episode, .catchup-program, .channel-row, .row');
  if (row) {
    const scope = row.closest('.episode-list, .guide, .channel-list, .catch-channels, [data-browse-pane="library"], [data-browse-pane="results"], .rows, .list-results') ?? row.parentElement;
    const rowClass = ['episode', 'catchup-program', 'channel-row', 'row'].find(name => row.classList.contains(name));
    if (scope && rowClass) return { scope, items: controls(scope).filter(item => item.closest('.' + rowClass) && !item.closest('[data-browse-toolbar]')) };
  }
  const list = active.closest('.categories, .season-list, .subscriptions');
  if (list && active.dataset.navigation === 'select-on-focus')
    return { scope: list, items: controls(list).filter(item => item.dataset.navigation === 'select-on-focus') };
}

// Remember only crossings between navigation regions, not individual
// arrow presses within a grid, list or toolbar.
const regionSelector = '.season-actions,.season-list header,.season-list,.categories header,.episode-list,.detail-hero .actions,.synopsis-toggle,.heading.with-back,.youtube-channel-actions,.youtube-feed-heading,[data-browse-toolbar],.poster-grid,.list-results,.rows,.rail,.sidebar nav,.profile-control,.settings-nav,.settings-main,[data-browse-pane]';
const oppositeDirection: Record<string, string> = { ArrowUp: 'ArrowDown', ArrowDown: 'ArrowUp', ArrowLeft: 'ArrowRight', ArrowRight: 'ArrowLeft' };
function navigationRegion(element: HTMLElement) {
  return element.closest(regionSelector) ?? element.closest('main');
}
function navigationScreen() {
  return document.querySelector('main .route-view > div:last-child') ?? document.querySelector('main > .heading') ?? document.querySelector('main');
}
function rememberControl(element: HTMLElement) {
  const id = element.dataset.focusId ?? element.getAttribute('aria-label') ?? element.getAttribute('href') ?? element.textContent?.trim();
  const scroll: { node: HTMLElement; top: number; left: number }[] = [];
  for (let node = element.parentElement; node; node = node.parentElement) {
    if (node.scrollHeight > node.clientHeight || node.scrollWidth > node.clientWidth)
      scroll.push({ node, top: node.scrollTop, left: node.scrollLeft });
  }
  return { element, id, region: navigationRegion(element), scroll };
}
type RegionOrigin = ReturnType<typeof rememberControl>;
function availableOrigin(origin: RegionOrigin) {
  if (!origin.region?.isConnected) return;
  const candidates = controls(origin.region).filter(element => navigationRegion(element) === origin.region);
  if (origin.region instanceof HTMLElement && origin.region.matches(selector) && origin.region.tabIndex >= 0 && origin.region.getClientRects().length) candidates.unshift(origin.region);
  if (origin.element.isConnected && candidates.includes(origin.element)) return origin.element;
  if (!origin.id) return;
  const matches = candidates.filter(element => (element.dataset.focusId ?? element.getAttribute('aria-label') ?? element.getAttribute('href') ?? element.textContent?.trim()) === origin.id);
  return matches.length === 1 ? matches[0] : undefined;
}
let directionalDestination: ((target: HTMLElement) => HTMLElement) | undefined;


// Restore focus after a mutation removes a focused media item (including
// actions performed in a modal). Keep the next surviving item, then the
// previous one; never move to an unrelated section simply by DOM index.
const recoveryCollections = [
  ['.poster-grid, .rail', '.card', '.card-link'],
  ['.episode-list', '.episode', 'button'],
  ['.guide', '.catchup-program', '.program'],
  ['.channel-list', '.channel-row', 'button'],
  ['.catch-channels, .list-results, .rows, [data-browse-pane="library"], [data-browse-pane="results"], .settings-main, .saved-connections', '.row', '.row-main'],
  ['.download-list', '.download-row', 'button'],
  ['.youtube-subscriptions, .subscriptions', '.subscription-row', 'button'],
  ['.categories, .season-list, .subscriptions', '[data-navigation="select-on-focus"]', ''],
] as const;
function installRemovalRecovery(recover: (target: HTMLElement, select: boolean) => void) {
  type Snapshot = { screen: Element | null; route: string; scope: Element; pane: Element | null;
    scopeSelector: string; itemSelector: string; primarySelector: string; item: HTMLElement;
    active: HTMLElement; index: number; entries: HTMLElement[]; keys: string[] };
  let saved: Snapshot | undefined;
  let timer: number | undefined;
  function primary(item: HTMLElement, query: string) {
    const available = controls(item);
    if (item.matches(selector) && item.tabIndex >= 0 && item.getClientRects().length) return item;
    return available.find(control => query && control.matches(query)) ?? available[0];
  }
  function key(item: HTMLElement, query: string) {
    // Identity lookup does not measure every item in a long collection.
    const control = item.matches(selector) ? item : item.querySelector<HTMLElement>(query || selector) ?? item.querySelector<HTMLElement>(selector);
    return item.dataset.transferId ?? control?.dataset.focusId ?? control?.getAttribute('aria-label') ?? control?.textContent?.trim() ?? item.textContent?.trim() ?? '';
  }
  function capture(target: HTMLElement) {
    if (target.closest('dialog, .player-overlay, .tv-fullscreen, .fixture-fullscreen')) return;
    saved = undefined;
    for (const [scopeSelector,itemSelector,primarySelector] of recoveryCollections) {
      const item = target.closest<HTMLElement>(itemSelector);
      const scope = item?.closest(scopeSelector);
      if (!item || !scope || scope === item) continue;
      const entries = [...scope.querySelectorAll<HTMLElement>(itemSelector)].filter(candidate => candidate.closest(scopeSelector) === scope);
      const index = entries.indexOf(item);
      if (index < 0) continue;
      saved = {screen:navigationScreen(),route:location.hash,scope,pane:scope.closest('[data-browse-pane],.shelf,.settings-main,.downloads-page'),
        scopeSelector,itemSelector,primarySelector,item,active:target,index,entries,keys:entries.map(entry=>key(entry,primarySelector))};
      return;
    }
  }
  const onFocus = (event: FocusEvent) => { if (event.target instanceof HTMLElement && event.target !== document.body) capture(event.target); };
  const onPointer = (event: PointerEvent) => {
    if (!(event.target instanceof Element) || event.target.closest('dialog')) return;
    const target=event.target.closest<HTMLElement>('button,a[href],[role="button"]');
    if (target) capture(target);
    else saved=undefined;
  };
  function restore() {
    const snapshot=saved;
    if (!snapshot || document.querySelector('dialog[open], .player-overlay, .tv-fullscreen, .fixture-fullscreen')) return;
    if (snapshot.route!==location.hash || snapshot.screen!==navigationScreen()) { saved=undefined; return; }
    const active=document.activeElement;
    if (active && active!==document.body && active!==document.documentElement) return;
    if (snapshot.active.isConnected && snapshot.item.isConnected && snapshot.active.getClientRects().length && !snapshot.active.matches(':disabled')) return;
    const scope=snapshot.scope.isConnected ? snapshot.scope :
      snapshot.pane?.isConnected ? (snapshot.pane.matches(snapshot.scopeSelector) ? snapshot.pane : snapshot.pane.querySelector(snapshot.scopeSelector)) : null;
    const entries=scope ? [...scope.querySelectorAll<HTMLElement>(snapshot.itemSelector)].filter(candidate=>candidate.closest(snapshot.scopeSelector)===scope) : [];
    const targetAt=(index:number) => {
      const old=snapshot.entries[index], id=snapshot.keys[index];
      const entry=entries.includes(old) ? old : id ? entries.find(candidate=>key(candidate,snapshot.primarySelector)===id) : undefined;
      if (!entry) return;
      const action = snapshot.active.dataset.transferAction;
      return (action && controls(entry).find(control => control.dataset.transferAction === action))
        || primary(entry,snapshot.primarySelector);
    };
    let target=targetAt(snapshot.index);
    for(let i=snapshot.index+1;!target && i<snapshot.entries.length;i++) target=targetAt(i);
    for(let i=snapshot.index-1;!target && i>=0;i--) target=targetAt(i);
    target ??= entries.length ? primary(entries[Math.min(snapshot.index,entries.length-1)],snapshot.primarySelector) : undefined;
    if(target) { recover(target,true); return; }
    // A loading placeholder is not an empty collection. Let the final
    // result settle before falling back to its controlling navigation.
    const parent=snapshot.pane?.isConnected ? snapshot.pane : scope;
    if (parent?.matches('[aria-busy="true"]') || parent?.querySelector('.refresh-indicator') ||
        /loading/i.test(parent?.querySelector('[role="status"]')?.textContent ?? '')) return;
    const main=document.querySelector('main');
    const category=main?.querySelector('[data-browse-pane="categories"]');
    const downloadTab = parent?.matches('.downloads-page')
      ? controls(parent).find(control => control.matches('.tabs [aria-pressed="true"]')) : undefined;
    const parentControl=downloadTab ?? (parent && controls(parent).find(control=>control.hasAttribute('data-list-config') || control.closest('header,[data-browse-toolbar]')))
      ?? (category && category!==parent ? controls(category).find(control=>control.matches('[aria-pressed="true"],.selected > button')) : undefined)
      ?? (main && controls(main).find(control=>control.closest('.library-tabs') && control.getAttribute('aria-pressed')==='true'))
      ?? (main && controls(main).find(control=>control.closest('.heading,[data-browse-toolbar="heading"],.library-tabs,.season-list')))
      ?? document.querySelector<HTMLElement>('.sidebar nav [aria-current="page"]');
    saved=undefined;
    if(parentControl) recover(parentControl,false);
  }
  const observer=new MutationObserver(()=>{
    if(!saved) return;
    if(timer===undefined) timer=window.setTimeout(()=>{timer=undefined;restore();},50);
  });
  observer.observe(document.body,{childList:true,subtree:true,attributes:true,attributeFilter:['open','disabled','hidden']});
  window.addEventListener('focusin',onFocus);
  window.addEventListener('pointerdown',onPointer,true);
  return ()=>{observer.disconnect();window.clearTimeout(timer);window.removeEventListener('focusin',onFocus);window.removeEventListener('pointerdown',onPointer,true);};
}

export function useDirectionalFocus() {
  useEffect(() => {
    const cleanupRecovery = installRemovalRecovery((target, select) => select ? focusForDirection(target) : focus(target));
    const toolbarOrigins = new WeakMap<Element, HTMLElement>();
    const paneOrigins = new WeakMap<Element, HTMLElement>();
    const playbackOrigins = new WeakMap<Element, HTMLElement>();
    let lastGridFocus: { pane: Element; id?: string } | undefined;
    function rememberFocus(event: FocusEvent) {
      const target = event.target;
      if (!(target instanceof HTMLElement)) return;
      const pane = target.closest('[data-browse-pane="results"]');
      lastGridFocus = pane && target.closest('.poster-grid') ? { pane, id: target.dataset.focusId } : undefined;
    }
    let paneObserver: MutationObserver | undefined;
    let paneTimer: number | undefined;
    function cancelPaneEntry() {
      paneObserver?.disconnect(); paneObserver = undefined;
      window.clearTimeout(paneTimer);
    }

    function navigate(event: KeyboardEvent) {
      cancelPaneEntry();
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
      if (event.repeat && event.key === 'Enter') { event.preventDefault(); return; }
      const active = document.activeElement;
      const textInput = active instanceof HTMLInputElement && textInputTypes.includes(active.type);
      if (isTv && event.key === 'Enter' && active instanceof HTMLInputElement && active.type === 'checkbox' && !active.disabled) {
        event.preventDefault();
        active.click();
        return;
      }
      if (isTv && event.key === 'Enter' && (textInput || active instanceof HTMLTextAreaElement) &&
          !active.readOnly && !active.disabled) {
        event.preventDefault();
        showTvKeyboard();
        return;
      }

      const axis = axes[event.key];
      const dialog = document.querySelector('dialog[open], .fixture-fullscreen');
      if (!(active instanceof HTMLElement)) {
        if (!axis) return;
        const candidates = controls(surface());
        if (candidates[0]) focusForDirection(candidates[0]);
        event.preventDefault();
        return;
      }
      if (active instanceof HTMLInputElement && axis?.[0]) {
        if (active.type === 'range') return;
        if (textInput && active.value && (active.selectionStart === null ||
            active.selectionStart !== active.selectionEnd ||
            (axis[0] < 0 ? active.selectionStart > 0 : active.selectionStart < active.value.length))) return;
      }
      if (active instanceof HTMLTextAreaElement) return;

      const overlay = active.closest<HTMLElement>('.player-overlay');
      const activeSurface = !dialog ? surface() : null;
      const openOverlay = overlay ?? (activeSurface instanceof HTMLElement && activeSurface.matches('.player-overlay') ? activeSurface : null);
      if (axis && openOverlay) {
        const [horizontal, vertical] = axis;
        const bar = overlay ? active.closest('.overlay-header, .playback-controls, .player-options, .tv-player-options') : null;
        if (horizontal) {
          if (active instanceof HTMLSelectElement && !bar?.matches('.player-options, .tv-player-options')) return;
          if (bar) {
            const items = controls(bar);
            event.preventDefault();
            items[items.indexOf(active) + horizontal]?.focus();
            return;
          }
        }
        if (vertical) {
          if (active instanceof HTMLSelectElement) return;
          const tiers = [
            controls(openOverlay.querySelector('.overlay-header') ?? openOverlay).filter(item => item.closest('.overlay-header')),
            controls(openOverlay).filter(item => item.matches('.seek')),
            controls(openOverlay).filter(item => item.closest('.player-options, .tv-player-options')),
            controls(openOverlay).filter(item => item.closest('.playback-controls')),
          ].filter(tier => tier.length > 0);
          const currentTier = tiers.findIndex(tier => tier.includes(active));
          if (currentTier >= 0) {
            const nextTier = tiers[currentTier + vertical];
            event.preventDefault();
            if (active.closest('.playback-controls') && vertical < 0) playbackOrigins.set(openOverlay, active);
            if (nextTier) {
              const remembered = nextTier[0]?.closest('.playback-controls') ? playbackOrigins.get(openOverlay) : undefined;
              (remembered && nextTier.includes(remembered) ? remembered : nextTier[0])?.focus();
            }
            return;
          }
        }
        if (!overlay) {
          const target = openOverlay.querySelector<HTMLElement>('[data-focus-id="play-pause"]') ?? controls(openOverlay)[0];
          if (target) focus(target);
          event.preventDefault();
          return;
        }
      }

      if (!dialog && !overlay) {
        const main = document.querySelector('main');
        const home = main?.querySelector('.home');
        const pane = active.closest<HTMLElement>('[data-browse-pane]');
        const toolbar = active.closest('[data-browse-toolbar]');
        const top = main?.querySelector('[data-browse-toolbar]');
        const sidebar = document.querySelector('.sidebar nav');
        const sidebarEntry = sidebar?.querySelector<HTMLElement>('[aria-current="page"]');
        const category = main?.querySelector('[data-browse-pane="categories"], [data-browse-pane="subscriptions"]');
        const result = main?.querySelector('[data-browse-pane="channels"], [data-browse-pane="results"], [data-browse-pane="library"]');
        const libraryTabs = main?.querySelector('.library-tabs[data-browse-toolbar]');
        const preview = main?.querySelector('[data-browse-pane="preview"]');

        function move(target?: HTMLElement | null) {
          event.preventDefault();
          if (!target) return;
          (axis ? focusForDirection : focus)(target, 'instant');
        }

        const downloads = active.closest('.downloads-page')
          ?? (active === document.body && axis?.[1] ? main?.querySelector('.downloads-page') : null);
        if (axis && downloads) {
          const tabs = downloads.querySelector('.tabs');
          const tabButtons = tabs ? controls(tabs) : [];
          const activeTab = tabButtons.find(button => button.getAttribute('aria-pressed') === 'true');
          const rows = [...downloads.querySelectorAll('.download-row')].filter(row => controls(row).length);
          const row = active.closest('.download-row');
          const retry = controls(downloads).find(button => button.closest('[role="alert"]'));
          const [dx, dy] = axis;
          if (tabs?.contains(active)) {
            if (dx) return move(tabButtons[tabButtons.indexOf(active) + dx] ?? (dx < 0 ? sidebarEntry : undefined));
            return move(dy > 0 ? (rows.length ? controls(rows[0])[0] : retry) : undefined);
          }
          if (row) {
            const actions = controls(row);
            if (dx) return move(actions[actions.indexOf(active) + dx] ?? (dx < 0 ? sidebarEntry : undefined));
            const index = rows.indexOf(row);
            const adjacent = rows[index + dy];
            if (!adjacent) return move(dy < 0 ? activeTab : undefined);
            const candidates = controls(adjacent);
            return move(candidates.find(button => button.dataset.transferAction === active.dataset.transferAction) ?? candidates[0]);
          }
          if (active === retry) return move(dx < 0 ? sidebarEntry : dy < 0 ? activeTab : undefined);
          // Extra or transient controls still belong to Downloads. Keep
          // vertical navigation local even when the list has no usable rows.
          if (dy) return move(activeTab ?? retry);
        }

        function enterPane(destination?: Element | null) {
          if (!destination) return move();
          const items = controls(destination).filter(item => !item.closest('[data-browse-toolbar]') && !item.hasAttribute('data-list-config'));
          const selected = items.find(item => item.matches('[data-navigation="select-on-focus"][aria-pressed="true"], .channel-row.selected > button, .selected > .row > .row-main, .program.selected, .subscription-row.is-current > button:first-child'));
          paneOrigins.set(destination, active as HTMLElement);
          const libraryControls = destination === result && libraryTabs ? controls(libraryTabs) : [];
          const target = selected ?? items[0] ?? libraryControls.find(item => item.getAttribute('aria-pressed') === 'true') ?? libraryControls[0];
          if (target) return move(target);
          move();
          if (!destination.querySelector('[role="status"]')) return;
          paneObserver = new MutationObserver(() => {
            if (document.activeElement !== active || !destination.isConnected) { cancelPaneEntry(); return; }
            const first = controls(destination).find(item => !item.closest('[data-browse-toolbar]') && !item.hasAttribute('data-list-config'));
            if (first) { cancelPaneEntry(); focusForDirection(first); }
          });
          paneObserver.observe(destination, { childList: true, subtree: true });
          paneTimer = window.setTimeout(cancelPaneEntry, 5000);
          window.dispatchEvent(new Event(browseNowEvent));
        }

        function enterToolbar(destination = top) {
          if (!destination) return move();
          const items = controls(destination);
          toolbarOrigins.set(destination, active as HTMLElement);
          const target = items.find(item => item.hasAttribute('data-browse-default')) ?? (destination.matches('.dates, .library-tabs, .youtube-tabs')
            ? items.find(item => item.getAttribute('aria-pressed') === 'true') ?? items[0]
            : destination.matches('.heading')
              ? active?.closest('.guide') ? items[items.length - 1] : items[0]
              : items[0]);
          move(target);
        }

        if (axis && category?.matches('.catch-channels') && result?.matches('.guide')) {
          const [horizontal, vertical] = axis;
          const dates = result.querySelector('.dates');
          const channels = controls(category).filter(item => item.matches('.row-main'));
          const selectedChannel = channels.find(item => item.getAttribute('aria-pressed') === 'true') ?? channels[0];
          const back = top?.querySelector<HTMLElement>('[aria-label="Back"]');
          const refresh = top?.querySelector<HTMLElement>('[data-catchup-refresh]');
          const programs = controls(result).filter(item => item.matches('.program'));
          const firstRecording = programs[0];
          const rows = [...result.querySelectorAll('.catchup-program')];
          if (toolbar && toolbar === top) {
            if (horizontal) {
              const items = controls(toolbar).filter(item => item === active || item.getAttribute('aria-disabled') !== 'true');
              return move(items[items.indexOf(active) + horizontal]);
            }
            if (vertical < 0 && active === refresh) {
              toolbarOrigins.set(toolbar, active);
              return move(back);
            }
            if (vertical > 0) {
              const origin = toolbarOrigins.get(active === refresh ? active : toolbar);
              return move(origin?.isConnected && origin !== active ? origin : selectedChannel ?? controls(category)[0]);
            }
            return move();
          }
          if (category.contains(active)) {
            if (horizontal < 0) return move(sidebarEntry);
            if (horizontal > 0) {
              // No deferred entry, date fallback, or error-button fallback.
              // A new Right press is required once recordings are ready.
              if (!firstRecording || result.getAttribute('aria-busy') === 'true') return move();
              paneOrigins.set(result, active);
              return move(firstRecording);
            }
            const rowControl = active.closest('.row')?.querySelector<HTMLElement>('.row-main');
            const index = rowControl ? channels.indexOf(rowControl) : -1;
            if (index === 0 && vertical < 0 && refresh) {
              toolbarOrigins.set(refresh, active);
              toolbarOrigins.set(top!, active);
              return move(refresh);
            }
            return move(index >= 0 ? channels[index + vertical] : undefined);
          }
          if (dates && toolbar === dates) {
            if (horizontal) {
              const buttons = controls(dates);
              return move(buttons[buttons.indexOf(active) + horizontal]);
            }
            if (vertical < 0 && top) {
              toolbarOrigins.set(top, active);
              return move(back);
            }
            if (result.getAttribute('aria-busy') === 'true' || !firstRecording) return move();
            const origin = toolbarOrigins.get(dates);
            return move(origin?.isConnected && origin.closest('.catchup-program') ? origin : firstRecording);
          }
          if (result.contains(active)) {
            const row = active.closest('.catchup-program');
            if (!row) return move(horizontal < 0 ? selectedChannel : undefined);
            if (horizontal < 0) {
              const origin = paneOrigins.get(result);
              return move(origin?.isConnected && category.contains(origin) ? origin : selectedChannel);
            }
            if (horizontal > 0) return move(directionalTarget(active, controls(row), axis, true));
            const index = rows.indexOf(row);
            if (index === 0 && vertical < 0) return enterToolbar(dates);
            const adjacent = rows[index + vertical];
            return move(adjacent ? nearestByX(active, controls(adjacent)) : undefined);
          }
        }

        if (toolbar) {
          const items = controls(toolbar);
          const index = items.indexOf(active);
          if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
            return move(items[index + (event.key === 'ArrowLeft' ? -1 : 1)]);
          }
          if (event.key === 'ArrowUp') return toolbar === top ? move() : enterToolbar();
          if (event.key === 'ArrowDown' || event.key === 'Escape' || event.key === 'BrowserBack') {
            const origin = toolbarOrigins.get(toolbar);
            const content = toolbar.getAttribute('data-browse-toolbar') === 'results'
              ? result : toolbar.closest('[data-browse-pane]') ?? result ?? category ?? main;
            const contentControls = content ? controls(content).filter(item => !item.closest('[data-browse-toolbar]') && !item.hasAttribute('data-list-config')) : [];
            const fallback = contentControls.find(item => item.matches('.channel-row.selected > button:first-child, [data-navigation="select-on-focus"][aria-pressed="true"]'))
              ?? contentControls.find(item => item.matches('.card-link, .row-main, .channel-row > button:first-child, .program')) ?? contentControls[0];
            const resultsFallback = toolbar !== libraryTabs && libraryTabs
              ? controls(libraryTabs).find(item => item.getAttribute('aria-pressed') === 'true') : undefined;
            return move(origin?.isConnected && origin.getClientRects().length ? origin : resultsFallback ?? fallback ?? sidebarEntry);
          }
        }

        const profileTrigger = document.querySelector<HTMLElement>('.profile-control > button');
        if (axis && active === profileTrigger) {
          if (event.key === 'ArrowDown' && sidebar) return move(controls(sidebar)[0]);
          return move();
        }

        if (axis && sidebar?.contains(active)) {
          if (event.key === 'ArrowRight') {
            if (home) {
              const firstCard = [...home.querySelectorAll('.rail')].flatMap(rail => controls(rail))[0];
              return move(firstCard);
            }
            const selectedSeason = main?.querySelector<HTMLElement>('.season-list [aria-pressed="true"]');
            if (selectedSeason) return move(selectedSeason);
            const moviePlay = main?.querySelector<HTMLElement>('.detail-hero.movie-hero .actions button:not(:disabled)');
            if (moviePlay) return move(moviePlay);
            if (category || result) return enterPane(category ?? result);
            const mainControls = main ? controls(main) : [];
            const activeTab = mainControls.find(item => item.matches('.settings-nav [aria-pressed="true"], .tabs [aria-pressed="true"]'));
            return move(activeTab ?? mainControls[0]);
          }
          if (event.key === 'ArrowLeft') return move();
          const items = controls(sidebar);
          const index = items.indexOf(active);
          if (index === 0 && axis[1] < 0) return move(profileTrigger);
          return move(items[index + axis[1]]);
        }

        if (axis && home) {
          const rail = active.closest('.rail');
          const shelf = active.closest('.home > .shelf');
          if (rail && shelf) {
            const [horizontal, vertical] = axis;
            if (horizontal) {
              const row = controls(rail);
              const index = row.indexOf(active);
              if (index === 0 && horizontal < 0) return move(sidebarEntry);
              return move(row[index + horizontal]);
            }
            const shelves = [...home.querySelectorAll(':scope > .shelf')];
            const origin = active.getBoundingClientRect();
            const center = origin.left + origin.width / 2;
            event.preventDefault();
            for (let index = shelves.indexOf(shelf) + vertical; index >= 0 && index < shelves.length; index += vertical) {
              const targetRail = shelves[index].querySelector('.rail');
              if (!targetRail) continue;
              const items = controls(targetRail);
              if (!items.length) continue;
              const viewport = targetRail.getBoundingClientRect();
              let nearest: HTMLElement | undefined;
              let distance = Infinity;
              for (const candidate of items) {
                const rect = candidate.getBoundingClientRect();
                if (rect.right <= viewport.left || rect.left >= viewport.right) continue;
                const delta = Math.abs(rect.left + rect.width / 2 - center);
                if (delta < distance) {
                  nearest = candidate;
                  distance = delta;
                }
              }
              const chosen = nearest ?? items[0];
              focus(chosen);
              return;
            }
            return;
          }
        }

        if (axis && pane && !main?.querySelector('.fixture-fullscreen')) {
          const kind = pane.dataset.browsePane;
          const items = controls(pane).filter(item => !item.closest('[data-browse-toolbar]'));
          const [horizontal, vertical] = axis;
          if (kind === 'library') {
            const row = active.closest('.row');
            const rowControl = row?.querySelector<HTMLElement>('.row-main') ?? active;
            if (horizontal) {
              if (row && (horizontal > 0 || active !== rowControl)) {
                const rowItems = controls(row);
                return move(rowItems[rowItems.indexOf(active) + horizontal]);
              }
              return move(sidebarEntry);
            }
            const rows = items.filter(item => item.matches('.row-main') || !item.closest('.row'));
            const index = rows.indexOf(rowControl);
            if (index === 0 && vertical < 0) {
              if (libraryTabs) {
                toolbarOrigins.set(libraryTabs, rowControl);
                const tabs = controls(libraryTabs);
                return move(tabs.find(item => item.getAttribute('aria-pressed') === 'true') ?? tabs[0]);
              }
              return enterToolbar();
            }
            return move(rows[index + vertical]);
          }
          if (kind === 'categories' || kind === 'subscriptions' || kind === 'channels') {
            if (horizontal) {
              if (active.hasAttribute('data-list-config')) return move();
              if (kind === 'channels') {
                if (horizontal > 0) return enterPane(preview);
                const origin = paneOrigins.get(pane);
                if (origin && category?.contains(origin)) return move(origin);
                return enterPane(category);
              }
              return horizontal < 0 ? move(sidebarEntry) : enterPane(result);
            }
            const index = items.indexOf(active);
            if (index === 0 && vertical < 0) return kind === 'subscriptions' ? enterToolbar(pane.querySelector('.youtube-tabs')) : enterToolbar();
            return move(items[index + vertical]);
          }

          // A grid advances by actual rows, never to another card in the same row.
          const grid = active.closest('.poster-grid');
          if (vertical && grid) {
            const rows = visualRows(items.filter(item => grid.contains(item)));
            const index = rows.findIndex(row => row.includes(active));
            const nextRow = rows[index + vertical];
            if (index >= 0 && nextRow) return move(nearestByX(active, nextRow));
            if (index >= 0 && vertical > 0) return move();
            if (index >= 0 && vertical < 0) return enterToolbar(pane.querySelector('[data-browse-toolbar]') ?? top);
          }
          const next = directionalTarget(active, items, axis, !!horizontal);
          if (next) return move(next);
          if (horizontal < 0) {
            const parent = kind === 'preview' ? result : category;
            const origin = paneOrigins.get(pane);
            if (origin && parent?.contains(origin)) return move(origin);
            return enterPane(parent);
          }
          if (vertical < 0) return enterToolbar(pane.querySelector('[data-browse-toolbar]') ?? top);
          return move();
        }
      }

      if (!axis) return;
      if (!isTv && active instanceof HTMLSelectElement) return;
      const candidates = controls(surface());
      if (!candidates.includes(active)) {
        // Never auto-activate a sidebar link when a card loses focus.
        const remembered = lastGridFocus?.pane.isConnected ? lastGridFocus : undefined;
        const pane = remembered?.pane ?? document.querySelector('main [data-browse-pane="results"]');
        const cards = pane ? controls(pane).filter(item => item.matches('.card-link, .row-main')) : [];
        const target = cards.find(item => item.dataset.focusId === remembered?.id) ?? cards[0];
        if (target) focus(target);
        else if (!pane && candidates[0]) focus(candidates[0]);
        event.preventDefault();
        return;
      }

      const [dx, dy] = axis;
      const settingsNav = active.closest('.settings-nav');
      const settingsMain = active.closest('.settings-main');
      if (settingsNav) {
        if (dy) {
          const tabs = controls(settingsNav);
          const next = tabs[tabs.indexOf(active) + dy];
          if (next) focusForDirection(next);
        } else if (dx < 0) {
          const settingsLink = document.querySelector<HTMLElement>('.sidebar nav [data-focus-id="nav:Settings"]')
            ?? document.querySelector<HTMLElement>('.sidebar nav [aria-current="page"]');
          if (settingsLink) focus(settingsLink);
        } else if (dx > 0) {
          const mainPanel = document.querySelector<HTMLElement>('.settings-main');
          const first = mainPanel ? visualRows(controls(mainPanel))[0]?.[0] : undefined;
          if (first) focus(first);
        }
        event.preventDefault();
        return;
      }
      if (settingsMain) {
        const rows = visualRows(candidates.filter(element => settingsMain.contains(element)));
        const rowIndex = rows.findIndex(row => row.includes(active));
        const colIndex = rowIndex >= 0 ? rows[rowIndex].indexOf(active) : -1;
        if (rowIndex >= 0) {
          if (dy) {
            const nextRow = rows[rowIndex + dy];
            const target = nextRow ? nearestByX(active, nextRow) : undefined;
            if (target) focus(target);
          } else if (dx > 0) {
            const next = rows[rowIndex][colIndex + 1];
            if (next) focus(next);
          } else if (dx < 0) {
            if (colIndex > 0) {
              focus(rows[rowIndex][colIndex - 1]);
            } else {
              const tab = candidates.find(element => element.matches('.settings-nav [aria-pressed="true"]'));
              if (tab) focus(tab);
            }
          }
        }
        event.preventDefault();
        return;
      }

      const openDialog = active.closest('dialog[open]');
      if (openDialog) {
        if (dy && openDialog.classList.contains('title-info')) {
          event.preventDefault();
          openDialog.scrollBy({ top: dy * openDialog.clientHeight * 0.65 });
          return;
        }
        const rows = visualRows(candidates.filter(element => openDialog.contains(element)));
        const rowIndex = rows.findIndex(row => row.includes(active));
        const colIndex = rowIndex >= 0 ? rows[rowIndex].indexOf(active) : -1;
        if (rowIndex >= 0) {
          if (dy) {
            const nextRow = rows[rowIndex + dy];
            const target = nextRow ? nearestByX(active, nextRow) : undefined;
            if (target) focus(target);
          } else if (dx) {
            const next = rows[rowIndex][colIndex + dx];
            if (next) focus(next);
          }
        }
        event.preventDefault();
        return;
      }

      const detailActions = active.closest('.detail-hero .actions');
      const movieDetails = document.querySelector('.detail-hero.movie-hero');
      if (dx && detailActions) {
        const actions = candidates.filter(element => detailActions.contains(element));
        const index = actions.indexOf(active);
        const next = movieDetails && dx < 0 && index === 0
          ? document.querySelector<HTMLElement>('.sidebar nav [aria-current="page"]')
          : actions[index + dx];
        if (next) focus(next);
        event.preventDefault();
        return;
      }

      const episodeLayout = active.closest('.episode-layout');
      const seasonList = active.closest('.season-list');
      const episodeList = active.closest('.episode-list');
      const episodeRow = active.closest('.episode-list :is(.row, .episode)');
      const activeSidebarEntry = document.querySelector<HTMLElement>('.sidebar nav [aria-current="page"]');
      const season = episodeLayout && candidates.find(element => episodeLayout.contains(element) && element.matches('.season-list [aria-pressed="true"]'));
      const firstEpisode = episodeLayout && candidates.find(element => episodeLayout.contains(element) && element.matches('.episode-list :is(.row-main, .episode > button:first-child)'));
      const showMore = candidates.find(element => element.matches('.detail-hero .synopsis-toggle'));
      const detailsToolbar = active.closest('.detail-hero .actions');
      const actionBar = document.querySelector('.detail-hero .actions');
      const detailActionButtons = actionBar ? candidates.filter(element => actionBar.contains(element)) : [];
      const showEpisodeLayout = document.querySelector('.episode-layout');
      const backToShows = candidates.find(element => element.matches('.heading.with-back :is(.icon-button, .mobile-back-button)'));
      // Series vertical navigation is explicit, independent of visual geometry.
      // The season toolbar is a separate tier from episode rows.
      if (showEpisodeLayout) {
        const seasonMenu = showEpisodeLayout.querySelector('.season-actions');
        const seasonButtons = seasonMenu ? controls(seasonMenu) : [];
        const firstRow = showEpisodeLayout.querySelector('.episode-list :is(.row, .episode)');
        const firstEpisodeButton = firstRow ? controls(firstRow)[0] : undefined;
        const moveTier = (target?: HTMLElement | null) => {
          event.preventDefault();
          if (target) focus(target);
        };
        if (active === backToShows && dy < 0) { moveTier(); return; }
        if (detailsToolbar && dy > 0) {
          moveTier(showMore ?? seasonButtons[0] ?? firstEpisodeButton); return;
        }
        if (seasonMenu?.contains(active)) {
          if (dx) moveTier(seasonButtons[seasonButtons.indexOf(active) + dx]);
          else if (dy < 0) moveTier(showMore ?? detailActionButtons[0] ?? backToShows);
          else if (dy > 0) moveTier(firstEpisodeButton);
          return;
        }
        if (episodeRow && dy) {
          const adjacent = dy < 0 ? episodeRow.previousElementSibling : episodeRow.nextElementSibling;
          if (adjacent?.matches('.row, .episode')) {
            const buttons = controls(adjacent);
            const index = Math.max(0, controls(episodeRow).indexOf(active));
            moveTier(buttons[Math.min(index, buttons.length - 1)]);
          } else if (dy < 0) moveTier(seasonButtons[0] ?? showMore ?? detailActionButtons[0] ?? backToShows);
          else moveTier();
          return;
        }
        if (active === showMore && dy > 0) { moveTier(seasonButtons[0] ?? firstEpisodeButton); return; }
      }
      if ((showEpisodeLayout || movieDetails) && active === backToShows && dy > 0) {
        if (detailActionButtons[0]) focus(detailActionButtons[0]);
        event.preventDefault();
        return;
      }
      if (movieDetails && active === backToShows && dx < 0) {
        event.preventDefault();
        return;
      }
      if (episodeLayout && dy < 0 && seasonList) {
        const seasons = controls(seasonList).filter(element => element.dataset.navigation === 'select-on-focus');
        const previous = seasons[seasons.indexOf(active) - 1];
        if (previous) { focusForDirection(previous); event.preventDefault(); return; }
        const refresh = candidates.find(element => element.matches('.season-list header .icon-button'));
        const target = active === refresh ? showMore ?? detailActionButtons[0] ?? backToShows : refresh ?? showMore ?? detailActionButtons[0] ?? backToShows;
        if (target) focus(target);
        event.preventDefault();
        return;
      }
      if (showMore && active === showMore && dy < 0) {
        const target = detailActionButtons[0] ?? backToShows;
        if (target) focus(target);
        event.preventDefault();
        return;
      }
      if (detailsToolbar && dy < 0) {
        if (backToShows) focus(backToShows);
        event.preventDefault();
        return;
      }
      if (dx && seasonList) {
        const target = dx < 0 ? activeSidebarEntry : firstEpisode;
        if (target) focus(target);
        event.preventDefault();
        return;
      }
      if (episodeLayout && dx && episodeList && !episodeRow) {
        const target = dx < 0 ? season : firstEpisode;
        if (target) focus(target);
        event.preventDefault();
        return;
      }
      if (dx && episodeRow && episodeLayout) {
        const rowControls = candidates.filter(element => episodeRow.contains(element));
        const next = rowControls[rowControls.indexOf(active) + dx];
        if (next) focus(next);
        else if (dx < 0 && season) focus(season);
        event.preventDefault();
        return;
      }

      const best = directionalTarget(active, candidates, axis);
      if (best) focusForDirection(best, 'instant');
      if (best || dx || isTv) event.preventDefault();
    }
    let memoryScreen: Element | null = null;
    let regionOrigins = new WeakMap<Element, Map<string, RegionOrigin>>();
    function runNavigation(event: KeyboardEvent) {
      const reverse = oppositeDirection[event.key];
      const active = document.activeElement;
      if (!reverse || !(active instanceof HTMLElement) || event.defaultPrevented ||
          event.altKey || event.ctrlKey || event.metaKey ||
          active.closest('dialog[open], .player-overlay, .fixture-fullscreen, .tv-fullscreen') ||
          document.querySelector('dialog[open], .player-overlay, .fixture-fullscreen, .tv-fullscreen')) {
        navigate(event); return;
      }
      // Catch-up owns its strict directional graph. Generic reverse-region
      // memory must not override a blocked edge or jump into the date strip.
      if (active.closest('.catch-layout, .page-catch-up .heading, .page-catchup .heading, .downloads-page')) {
        navigate(event); return;
      }
      const screen = navigationScreen();
      if (screen !== memoryScreen) { memoryScreen = screen; regionOrigins = new WeakMap(); }
      const region = navigationRegion(active);
      if (!screen || !region) { navigate(event); return; }
      const source = rememberControl(active);
      const origin = regionOrigins.get(region)?.get(event.key);
      let proposed = false;
      function restoreOrigin() {
        const target = origin && availableOrigin(origin);
        if (!target || !origin) return;
        for (const { node, top, left } of origin.scroll) {
          if (node.isConnected) { node.scrollTop = top; node.scrollLeft = left; }
        }
        return target;
      }
      const previousResolver = directionalDestination;
      directionalDestination = target => {
        proposed = true;
        // Inside a region the normal navigation rules always win.
        return navigationRegion(target) === region ? target : restoreOrigin() ?? target;
      };
      try {
        navigate(event);
        // Some branches intentionally have no default exit in one direction.
        // A remembered reverse crossing still makes that exit available.
        if (!proposed && event.defaultPrevented && document.activeElement === active && origin) {
          const target = restoreOrigin();
          if (target) focusForDirection(target);
        }
      } finally { directionalDestination = previousResolver; }
      const target = document.activeElement;
      const destination = target instanceof HTMLElement ? navigationRegion(target) : null;
      if (destination && destination !== region && navigationScreen() === screen) {
        const paths = regionOrigins.get(destination) ?? new Map<string, RegionOrigin>();
        paths.set(reverse, source);
        regionOrigins.set(destination, paths);
      }
    }

    // At a collection boundary, wait for keyup to distinguish a tap from
    // the beginning of a hold. Repeated keydowns cancel the pending exit.
    let held: { key: string; scope: Element; origin: HTMLElement; pendingExit: boolean; repeated: boolean } | undefined;
    function clearHold() { held = undefined; }
    function handleKeyDown(event: KeyboardEvent) {
      if (traceUi && event.key.startsWith('Arrow')) {
        const start = event.timeStamp;
        requestAnimationFrame(() => console.debug('media-hub key-to-frame ms', performance.now() - start,
          'focusLost', document.activeElement === document.body));
      }
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || !['ArrowUp', 'ArrowDown'].includes(event.key)) {
        if (held && event.key !== held.key) clearHold();
        runNavigation(event);
        return;
      }
      const active = document.activeElement;
      const collection = active instanceof HTMLElement ? verticalCollection(active) : undefined;
      if (held?.key !== event.key) clearHold();
      if (event.repeat && held) {
        held.repeated = true;
        held.pendingExit = false;
        if (!collection || collection.scope !== held.scope) {
          event.preventDefault();
          return;
        }
      }
      if (!collection || !(active instanceof HTMLElement)) { runNavigation(event); return; }
      const rows = visualRows(collection.items);
      const index = rows.findIndex(row => row.includes(active));
      if (index < 0) { runNavigation(event); return; }
      const adjacent = rows[index + (event.key === 'ArrowUp' ? -1 : 1)];
      if (!held || !event.repeat) held = {
        key: event.key, scope: collection.scope, origin: active, pendingExit: !adjacent && !event.repeat, repeated: event.repeat
      };
      if (event.repeat) {
        event.preventDefault();
        const target = adjacent && nearestByX(active, adjacent);
        if (target) focusForDirection(target);
        return;
      }
      if (!adjacent) { event.preventDefault(); return; }
      runNavigation(event);
    }
    function handleKeyUp(event: KeyboardEvent) {
      if (held?.key !== event.key) return;
      const previous = held;
      clearHold();
      if (previous.pendingExit && !previous.repeated && previous.origin.isConnected && document.activeElement === previous.origin) {
        event.preventDefault();
        runNavigation(new KeyboardEvent('keydown', { key: event.key, cancelable: true }));
      }
    }
    window.addEventListener('keydown', handleKeyDown);
    window.addEventListener('keyup', handleKeyUp);
    window.addEventListener('blur', clearHold);
    window.addEventListener('pointerdown', clearHold);
    window.addEventListener('focusin', rememberFocus);
    window.addEventListener('pointerdown', cancelPaneEntry);
    return () => { cleanupRecovery(); cancelPaneEntry(); window.removeEventListener('focusin', rememberFocus); window.removeEventListener('keydown', handleKeyDown); window.removeEventListener('keyup', handleKeyUp); window.removeEventListener('blur', clearHold); window.removeEventListener('pointerdown', clearHold); window.removeEventListener('pointerdown', cancelPaneEntry); };
  }, []);
}

export function usePlaybackFocus() {
  const lastControl = useRef<HTMLButtonElement>(null);
  return (event: ReactKeyboardEvent<HTMLElement>) => {
    if (!isTv || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
    const { currentTarget: player, key, target } = event;
    const seek = player.querySelector<HTMLInputElement>('.seek:not(:disabled)');
    const playbackButtons = [...player.querySelectorAll<HTMLButtonElement>('.playback-controls > button:not(:disabled)')];
    const index = playbackButtons.findIndex(button => button === target);
    if (index >= 0 && (key === 'ArrowLeft' || key === 'ArrowRight')) {
      event.preventDefault();
      playbackButtons[index + (key === 'ArrowLeft' ? -1 : 1)]?.focus();
    } else if (index >= 0 && key === 'ArrowUp' && seek) {
      event.preventDefault();
      lastControl.current = playbackButtons[index];
      seek.focus();
    } else if (seek && target === seek && key === 'ArrowDown' && playbackButtons.length) {
      event.preventDefault();
      const previous = lastControl.current;
      (previous && playbackButtons.includes(previous) ? previous : playbackButtons[0]).focus();
    }
  };
}

interface FocusSnapshot {
  id: ReturnType<typeof identity>;
  zone: string | null | undefined;
  index: number;
  scroll: [number, number][];
}

export function captureFocus(): FocusSnapshot {
  const candidates = controls(document);
  const element = document.activeElement;
  const index = element instanceof HTMLElement ? candidates.indexOf(element) : -1;
  return {
    id: index >= 0 ? identity(candidates[index]) : undefined,
    zone: index >= 0 ? candidates[index].closest('[aria-label]:not(button):not(input)')?.getAttribute('aria-label') : undefined,
    index,
    scroll: [...document.querySelectorAll(scrollable)].map(node => [node.scrollLeft, node.scrollTop]),
  };
}

export function restoreFocus(snapshot?: FocusSnapshot) {
  const candidates = controls(document);
  const exact = snapshot?.id ? candidates.find(element => identity(element) === snapshot.id &&
      element.closest('[aria-label]:not(button):not(input)')?.getAttribute('aria-label') === snapshot.zone) : undefined;
  const target = exact ?? (snapshot?.id ? candidates.at(snapshot.index) : undefined);
  const fallback = (isTv ? candidates.find(element => element.matches('.detail-hero [data-focus-id="detail-play"]')) : undefined)
    ?? candidates.find(element => element.matches('.detail-hero .actions .selected, .playback-controls > [data-focus-id="play-pause"]'))
    ?? candidates.find(element => element.matches('.playback-controls > button:first-child'))
    ?? candidates.find(element => element.matches('nav [aria-current="page"]')) ?? candidates[0];
  if (target || isTv) (target ?? fallback)?.focus({ preventScroll: true });
  document.querySelectorAll(scrollable).forEach((node, index) => {
    const [left, top] = snapshot?.scroll[index] ?? [0, 0];
    node.scrollTo({ left, top, behavior: 'instant' });
  });
  return !!exact;
}

export function focusSection() {
  const main = document.querySelector('main');
  if (!main) return;
  const candidates = controls(main);
  const first = candidates.find(element => element.matches('.downloads-page .tabs [aria-pressed="true"]'))
    ?? candidates.find(element => element.matches('.card-link, .row-main, .categories .selected, .channel-row.selected > button'))
    ?? candidates[0];
  if (first) focus(first);
}

export const ViewEntry = createContext(0);
const viewState = new Map<string, unknown>();

export function discardViewsAfter(id: number) {
  for (const key of viewState.keys()) if (Number(key.split(':', 1)[0]) > id) viewState.delete(key);
}
export function useViewState<T>(name: string, initial: T): [T, (value: SetStateAction<T>) => void] {
  const key = `${useContext(ViewEntry)}:${name}`;
  const [value, setValue] = useState<T>(() => viewState.has(key) ? viewState.get(key) as T : initial);
  return [value, next => {
    const updated = typeof next === 'function' ? (next as (value: T) => T)(value) : next;
    viewState.set(key, updated);
    setValue(updated);
  }];
}

// Fullscreen controls and popovers claim Back before the route changes.
export function useBackLayer(active: boolean, dismiss: () => void, canDismiss?: () => boolean) {
  const callback = useRef(dismiss);
  callback.current = dismiss;
  const allowed = useRef(canDismiss);
  allowed.current = canDismiss;
  useLayoutEffect(() => {
    if (!active) return;
    const close = (event: Event) => {
      if (event.defaultPrevented || allowed.current?.() === false) return;
      event.preventDefault();
      callback.current();
    };
    window.addEventListener('media-hub-dismiss', close);
    return () => window.removeEventListener('media-hub-dismiss', close);
  }, [active]);
}
