import { useEffect } from 'react';

const selector = 'button:not(:disabled),a[href],summary,input:not(:disabled),select:not(:disabled),[tabindex="0"]';
const axes = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };

function controls(scope: ParentNode) {
  return [...scope.querySelectorAll<HTMLElement>(selector)].filter(element =>
    element.getAttribute('tabindex') !== '-1' && element.getClientRects().length && getComputedStyle(element).visibility === 'visible');
}

let directionalSelection = false;
export const isDirectionalSelection = () => directionalSelection;

function focusForDirection(element: HTMLElement, select = true) {
  element = directionalDestination?.(element) ?? element;
  directionalSelection = select;
  try {
    element.focus({ preventScroll: true });
    element.scrollIntoView({ inline: 'nearest', block: 'nearest', behavior: 'instant' });
    if (select && document.activeElement === element && element.dataset.navigation === 'select-on-focus' &&
        !element.matches('[aria-pressed="true"], [aria-current="page"], :disabled, [aria-disabled="true"]')) element.click();
  } finally { directionalSelection = false; }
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
    return control?.dataset.focusId ?? control?.getAttribute('aria-label') ?? control?.textContent?.trim() ?? item.textContent?.trim() ?? '';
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
      saved = {screen:navigationScreen(),route:location.hash,scope,pane:scope.closest('[data-browse-pane],.shelf,.settings-main'),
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
      return entry && primary(entry,snapshot.primarySelector);
    };
    let target=targetAt(snapshot.index);
    for(let i=snapshot.index+1;!target && i<snapshot.entries.length;i++) target=targetAt(i);
    for(let i=snapshot.index-1;!target && i>=0;i--) target=targetAt(i);
    target ??= entries.length ? primary(entries[Math.min(snapshot.index,entries.length-1)],snapshot.primarySelector) : undefined;
    if(target) { recover(target,true); return; }
    // A loading placeholder is not an empty collection. Let the final
    // result settle before falling back to its controlling navigation.
    const parent=snapshot.pane?.isConnected ? snapshot.pane : scope;
    if(parent?.querySelector('[role="status"]') && /loading/i.test(parent.querySelector('[role="status"]')?.textContent ?? '')) return;
    const main=document.querySelector('main');
    const category=main?.querySelector('[data-browse-pane="categories"]');
    const parentControl=(parent && controls(parent).find(control=>control.hasAttribute('data-list-config') || control.closest('header,[data-browse-toolbar]')))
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
    const cleanupRecovery = installRemovalRecovery((target, select) => focusForDirection(target, select));
    const toolbarOrigins = new WeakMap<Element, HTMLElement>();
    const paneOrigins = new WeakMap<Element, HTMLElement>();

    function navigate(event: KeyboardEvent) {
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
      const active = document.activeElement;
      const dialog = document.querySelector('dialog[open], .fixture-fullscreen');
      const axis = axes[event.key as keyof typeof axes];
      if (!(active instanceof HTMLElement)) return;

      if (axis?.[1] && dialog?.classList.contains('title-info')) {
        event.preventDefault();
        dialog.scrollBy({ top: axis[1] * dialog.clientHeight * 0.65 });
        return;
      }
      const overlay = active.closest<HTMLElement>('.player-overlay');
      if (axis && overlay) {
        const [horizontal, vertical] = axis;
        const bar = active.closest('.overlay-header, .playback-controls, .player-options');
        if (horizontal) {
          if (active instanceof HTMLInputElement && active.type === 'range') return;
          if (active instanceof HTMLSelectElement && !bar?.matches('.player-options')) return;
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
            controls(overlay.querySelector('.overlay-header') ?? overlay).filter(item => item.closest('.overlay-header')),
            controls(overlay).filter(item => item.matches('.seek')),
            controls(overlay).filter(item => item.closest('.player-options')),
            controls(overlay).filter(item => item.closest('.playback-controls')),
          ].filter(tier => tier.length > 0);
          const currentTier = tiers.findIndex(tier => tier.includes(active));
          if (currentTier >= 0) {
            const nextTier = tiers[currentTier + vertical];
            event.preventDefault();
            if (nextTier) nextTier[0]?.focus();
            return;
          }
        }
      }

      if (!dialog) {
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
          focusForDirection(target, !!axis);
        }

        function enterPane(destination?: Element | null) {
          if (!destination) return move();
          const items = controls(destination).filter(item => !item.closest('[data-browse-toolbar]') && !item.hasAttribute('data-list-config'));
          const selected = items.find(item => item.matches('[data-navigation="select-on-focus"][aria-pressed="true"], .channel-row.selected > button, .selected > .row > .row-main, .program.selected'));
          paneOrigins.set(destination, active as HTMLElement);
          const libraryControls = destination === result && libraryTabs ? controls(libraryTabs) : [];
          move(selected ?? items[0] ?? libraryControls.find(item => item.getAttribute('aria-pressed') === 'true') ?? libraryControls[0]);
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
              focusForDirection(chosen, false);
              return;
            }
            return;
          }
        }

        const episodeLayout = active.closest('.episode-layout');
        const seasonList = active.closest('.season-list');
        const episodeList = active.closest('.episode-list');
        const episodeRow = active.closest('.episode-list :is(.row, .episode)');
        const showMore = document.querySelector<HTMLElement>('.detail-hero .synopsis-toggle');
        const detailActions = active.closest('.detail-hero .actions');
        const actionBar = document.querySelector('.detail-hero .actions');
        const actionButtons = actionBar ? controls(actionBar) : [];
        const movieDetails = document.querySelector('.detail-hero.movie-hero');
        const showEpisodeLayout = document.querySelector('.episode-layout');
        const backToShows = document.querySelector<HTMLElement>('.heading.with-back :is(.icon-button, .mobile-back-button)');
        const detailControls = controls(episodeLayout ?? document);
        const season = detailControls.find(element => element.matches('.season-list [aria-pressed="true"]'));
        const firstEpisode = detailControls.find(element => element.matches('.episode-list :is(.row-main, .episode > button:first-child)'));
        const [detailDx, detailDy] = axis ?? [0, 0];
        if (axis && !main?.querySelector('.fixture-fullscreen') && (episodeLayout || active === showMore || detailActions || ((showEpisodeLayout || movieDetails) && active === backToShows))) {
          const moveDetails = (target?: HTMLElement | null) => {
            event.preventDefault();
            if (!target) return;
            focusForDirection(target);
          };
          if (showEpisodeLayout) {
            const seasonMenu = showEpisodeLayout.querySelector('.season-actions');
            const seasonButtons = seasonMenu ? controls(seasonMenu) : [];
            const firstRow = showEpisodeLayout.querySelector('.episode-list :is(.row, .episode)');
            const firstEpisodeButton = firstRow ? controls(firstRow)[0] : undefined;
            if (active === backToShows && detailDy < 0) { moveDetails(); return; }
            if (detailActions && detailDy > 0) {
              moveDetails(showMore ?? seasonButtons[0] ?? firstEpisodeButton); return;
            }
            if (seasonMenu?.contains(active)) {
              if (detailDx) moveDetails(seasonButtons[seasonButtons.indexOf(active) + detailDx]);
              else if (detailDy < 0) moveDetails(showMore ?? actionButtons[0] ?? backToShows);
              else if (detailDy > 0) moveDetails(firstEpisodeButton);
              return;
            }
            if (episodeRow && detailDy) {
              const adjacent = detailDy < 0 ? episodeRow.previousElementSibling : episodeRow.nextElementSibling;
              if (adjacent?.matches('.row, .episode')) {
                const buttons = controls(adjacent);
                const index = Math.max(0, controls(episodeRow).indexOf(active));
                moveDetails(buttons[Math.min(index, buttons.length - 1)]);
              } else if (detailDy < 0) moveDetails(seasonButtons[0] ?? showMore ?? actionButtons[0] ?? backToShows);
              else moveDetails();
              return;
            }
            if (active === showMore && detailDy > 0) { moveDetails(seasonButtons[0] ?? firstEpisodeButton); return; }
          }
          if (detailDy > 0 && (showEpisodeLayout || movieDetails) && active === backToShows) {
            moveDetails(actionButtons[0]);
            return;
          }
          if (detailDx < 0 && movieDetails && active === backToShows) {
            event.preventDefault();
            return;
          }
          if (detailDy && seasonList && episodeLayout) {
            const seasons = controls(seasonList).filter(element => element.dataset.navigation === 'select-on-focus');
            const adjacent = seasons[seasons.indexOf(active) + detailDy];
            if (adjacent) { moveDetails(adjacent); return; }
            if (detailDy > 0) { event.preventDefault(); return; }
            const refresh = document.querySelector<HTMLElement>('.season-list header .icon-button');
            moveDetails(active === refresh ? showMore ?? actionButtons[0] ?? backToShows : refresh ?? showMore ?? actionButtons[0] ?? backToShows);
            return;
          }
          if (detailDy < 0 && active === showMore) {
            moveDetails(actionButtons[0] ?? backToShows);
            return;
          }
          if (detailDy < 0 && detailActions) {
            moveDetails(backToShows);
            return;
          }
          if (detailDx && seasonList && episodeLayout) {
            moveDetails(detailDx < 0 ? sidebarEntry : firstEpisode);
            return;
          }
          if (detailDx && episodeList && episodeLayout && !episodeRow) {
            moveDetails(detailDx < 0 ? season : firstEpisode);
            return;
          }
          if (detailDx && episodeRow && episodeLayout) {
            const rowControls = controls(episodeRow);
            const next = rowControls[rowControls.indexOf(active) + detailDx];
            moveDetails(next ?? (detailDx < 0 ? season : undefined));
            return;
          }
          if (detailDx && detailActions) {
            const index = actionButtons.indexOf(active);
            const next = movieDetails && detailDx < 0 && index === 0
              ? document.querySelector<HTMLElement>('.sidebar nav [aria-current="page"]')
              : actionButtons[index + detailDx];
            moveDetails(next);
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
      if (active instanceof HTMLInputElement && (active.type === 'search' || active.type === 'text' || active.type === 'range') && axis[0]) return;
      if (active instanceof HTMLSelectElement) return;
      const candidates = controls(dialog ?? document);
      const settingsNav = !dialog && active.closest('.settings-nav');
      const settingsMain = !dialog && active.closest('.settings-main');
      if (settingsNav) {
        const tabs = controls(settingsNav);
        const target = axis[1] ? tabs[tabs.indexOf(active) + axis[1]]
          : axis[0] > 0 ? candidates.find(element => element.closest('.settings-main'))
          : document.querySelector<HTMLElement>('.sidebar nav [aria-current="page"]');
        event.preventDefault();
        if (target) focusForDirection(target);
        return;
      }
      if (settingsMain && axis[0] < 0 && active === controls(settingsMain)[0]) {
        const tab = candidates.find(element => element.matches('.settings-nav [aria-pressed="true"]'));
        event.preventDefault();
        if (tab) focusForDirection(tab);
        return;
      }
      const best = candidates.includes(active) ? directionalTarget(active, candidates, axis) : document.querySelector<HTMLElement>('main .poster-grid .card-link') ?? candidates[0];
      if (best) {
        event.preventDefault();
        focusForDirection(best, candidates.includes(active));
      }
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
      if (active.closest('.catch-layout, .page-catch-up .heading, .page-catchup .heading')) {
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
    return () => { cleanupRecovery(); window.removeEventListener('keydown', handleKeyDown); window.removeEventListener('keyup', handleKeyUp); window.removeEventListener('blur', clearHold); window.removeEventListener('pointerdown', clearHold); };
  }, []);
}
