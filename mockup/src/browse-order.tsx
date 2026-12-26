import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowUpDown, ChevronDown, Pin } from 'lucide-react';
import { Button, Dialog, IconButton, MaterialIcon } from './ui';

export type BaseSort = 'name' | 'name_desc' | 'updated' | 'updated_asc' | 'channel_number' | 'channel_number_desc';
export type BrowseSort = BaseSort | 'recent';
export type BrowseKind = 'live' | 'movie' | 'series' | 'youtube' | 'favorites';
export type BrowsePreferences = {
  list: boolean;
  sort: BrowseSort;
  fallback: BaseSort;
  pinFavorites: boolean;
};

function allowedBrowseSorts(kind: BrowseKind): BrowseSort[] {
  if (kind === 'live') return ['recent', 'name', 'name_desc', 'channel_number', 'channel_number_desc'];
  if (kind === 'favorites') return ['name', 'name_desc', 'updated', 'updated_asc'];
  return kind === 'movie' ? ['name', 'name_desc', 'updated'] : ['recent', 'name', 'name_desc', 'updated'];
}

function readBrowsePreferences(storageKey: string, kind: BrowseKind, defaultSort?: BaseSort): BrowsePreferences {
  const options = allowedBrowseSorts(kind);
  const defaultPreferences: BrowsePreferences = {
    list: false, sort: defaultSort ?? options[0], fallback: defaultSort ?? 'name', pinFavorites: true,
  };
  try {
    const raw = localStorage.getItem(storageKey);
    if (!raw) return defaultPreferences;
    const parsed = JSON.parse(raw) as Partial<BrowsePreferences> | null;
    if (!parsed || typeof parsed !== 'object') return defaultPreferences;
    const sort = parsed.sort && options.includes(parsed.sort) ? parsed.sort : defaultPreferences.sort;
    const fallback = parsed.fallback && options.includes(parsed.fallback) ? parsed.fallback : defaultPreferences.fallback;
    const hasRecent = options.includes('recent');
    return {
      list: typeof parsed.list === 'boolean' ? parsed.list : defaultPreferences.list,
      // Older preferences contain just the order to use for unplayed titles.
      sort: parsed.fallback || !hasRecent ? sort : 'recent',
      fallback: sort === 'recent' ? fallback : sort,
      pinFavorites: typeof parsed.pinFavorites === 'boolean'
        ? parsed.pinFavorites
        : defaultPreferences.pinFavorites,
    };
  } catch {
    return defaultPreferences;
  }
}

export function useBrowsePreferences(storageKey: string, kind: BrowseKind, defaultSort?: BaseSort) {
  const [prefs, setPrefs] = useState<BrowsePreferences>(() => readBrowsePreferences(storageKey, kind, defaultSort));
  useEffect(() => {
    setPrefs(readBrowsePreferences(storageKey, kind, defaultSort));
  }, [storageKey, kind, defaultSort]);
  const update = useCallback((patch: Partial<BrowsePreferences>) => {
    setPrefs(current => {
      const next = { ...current, ...patch };
      if (next.sort !== 'recent') next.fallback = next.sort;
      try {
        localStorage.setItem(storageKey, JSON.stringify(next));
      } catch { /* ignore storage errors */ }
      return next;
    });
  }, [storageKey]);
  return [prefs, update] as const;
}

const labels: Record<BrowseSort, string> = {
  recent: 'Recently played', name: 'Alphabetical (A–Z)', name_desc: 'Reverse alphabetical (Z–A)',
  updated: 'Last update (newest first)', updated_asc: 'Last update (oldest first)',
  channel_number: 'Channel number (ascending)', channel_number_desc: 'Channel number (descending)',
};
const short: Record<BrowseSort, string> = {
  recent: 'Recent', name: 'A–Z', name_desc: 'Z–A', updated: 'Last update', updated_asc: 'Last update',
  channel_number: 'Ch.', channel_number_desc: 'Ch.',
};

export function BrowseOrderControls({ kind, sort, pinFavorites, favoritesOnly, hidePin = false, iconOnly = false, changeSort, changePin }: {
  kind: BrowseKind; sort: BrowseSort; pinFavorites: boolean; favoritesOnly: boolean; hidePin?: boolean; iconOnly?: boolean;
  changeSort: (value: BrowseSort) => void; changePin: (value: boolean) => void;
}) {
  const [open, setOpen] = useState(false);
  const close = () => setOpen(false);
  const initialFocus = useRef<HTMLButtonElement>(null);
  const options = allowedBrowseSorts(kind);
  const focusedOption = options.includes(sort) ? sort : options[0];
  return <>
    {iconOnly
      ? <IconButton data-browse-default label={'Sort: ' + labels[sort]} aria-haspopup="dialog" aria-expanded={open}
          onClick={() => setOpen(true)}><ArrowUpDown /></IconButton>
      : <Button data-browse-default onClick={() => setOpen(true)} aria-label={'Sort: ' + labels[sort]}>Sort: {short[sort]}{(sort === 'channel_number' || sort === 'updated_asc') && <> <MaterialIcon name="arrow_upward" /></>}{(sort === 'channel_number_desc' || sort === 'updated') && <> <MaterialIcon name="arrow_downward" /></>} <ChevronDown size={16} /></Button>}
    {!hidePin && (iconOnly
      ? <IconButton label="Pin favourites" aria-pressed={pinFavorites} disabled={favoritesOnly}
          onClick={() => changePin(!pinFavorites)}><Pin fill={pinFavorites ? 'currentColor' : 'none'} /></IconButton>
      : <label className="browse-pin"><input type="checkbox" checked={pinFavorites} disabled={favoritesOnly}
          onChange={event => changePin(event.target.checked)} />Pin favourites</label>)}
    {open && <Dialog title="Sort titles" close={close} initialFocus={initialFocus}>
      <div className="sort-options">{options.map(value =>
        <Button key={value} ref={value === focusedOption ? initialFocus : undefined} primary={sort === value} aria-pressed={sort === value}
          onClick={() => { changeSort(value); close(); }}>{labels[value]}</Button>)}</div>
    </Dialog>}
  </>;
}
