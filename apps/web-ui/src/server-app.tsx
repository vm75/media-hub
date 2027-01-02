import { traceUi } from './diagnostics';
import { Profiler, createContext, useContext, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { EpisodePreview } from './ui';
import { ArrowRight, Check, CheckCheck, ChevronDown, ChevronLeft, ChevronRight, CircleAlert, Clapperboard, Clock, Edit3, Eye, EyeOff, Film, Grid2X2, Heart, History, House, Info, List, ListVideo, Maximize, Menu, Minimize, MoreHorizontal, Pause, Play, RefreshCw, RotateCcw, RotateCw, Search, Server, Settings, SkipBack, SkipForward, Square, Trash2, Tv, User, Users, Volume2, VolumeX, X } from 'lucide-react';
import type { ServerBridge, SavedGrant } from './server-bridge';
import { BrowseOrderControls, useBrowsePreferences } from './browse-order';
import { ServerApi, ServerError, itemKey, type ArchiveGuide, type BaseSort, type BrowseOrder, type CatalogIndex, type CatalogTitle, type CatalogWindow, type CatalogJobStatus, type LocalEpisode, type LocalLibraryRoot, type Portal, type PortalInput, type ServerCategory, type ServerProfile, type ServerItem, type ServerKind, type Selection, type Series, type HistoryRow, type ServerEvent, type YouTubeVideo, type YouTubeChannel, type YouTubeLibraryItem, type Transfer, type TransferSelection } from './server-api';
import { ServerPlayback } from './server-playback';
import { RemotePlaybackController, type RemoteApproval } from './remote-control';
import { RemoteSettings } from './remote-settings';
import { browseSelectionDelay, captureFocus, deferBrowseRead, focusForDirection, focusSection, isDirectionalSelection, selectionOrigin, restoreFocus, useBackLayer, useDirectionalFocus, useViewState, ViewEntry } from './navigation';
import { checkForUpdates, isTv, usePlayback } from './platform';
import { browserPlayer } from './browser-player';
import { HOLD_DURATION_MS, useHoldAction, ActionDialog, Artwork, ArtworkLoader, clearArtworkScope, BrowseLoadMarker, Button, Card, CatchupDates, Dialog, DownloadGlyph, RecordGlyph, StopRecordingGlyph, Empty, Favorite, FavoriteIndicator, Filter, Heading, IconButton, Meter, PlaybackProgress, RefreshIndicator, Row, RowArtwork, Shelf, Tabs, Thumbnail, WatchNextGlyph, SidebarBrand, useIsMobile } from './ui';
import { clock, type Media } from './catalog';
import { useYouTubeLaunch, type LaunchVideo, type YouTubeReturn, ServerYouTube, YouTubeSettings, VideoDetails, usePage } from './server-youtube';
import logoUrl from './logo.png';

type Page = 'Home' | 'Live TV' | 'Catch-up' | 'Movies' | 'TV Shows' | 'Search' | 'Favorites' | 'Watch History' | 'Settings' | 'YouTube' | 'Downloads' | 'Details' | 'Player';
const pageLabel = (page: Page) => page === 'Favorites' ? 'Favourites' : page;
let nextEntry = 10000;
type Completion = Extract<Selection, { kind: 'series' }> | { kind: 'movie'; id?: string } | { kind: 'download'; id: string } | YouTubeReturn;
type Route = { page: Page; savedKind?: Transfer['kind']; remoteApproval?: RemoteApproval; item?: ServerItem; selection?: Selection; episode?: string; settingsTab?: string; youtubeChannel?: YouTubeChannel; youtubeVideoId?: string; targetEpisode?: { season: string; episode: string }; goLiveItem?: ServerItem; footerTitle?: string; subtitle?: string; liveCategory?: string };
type NavigationEntry = { route: Route; entry: number; focus?: ReturnType<typeof captureFocus> };
type BrowserTrail = { scope: string; entries: NavigationEntry[]; index: number };
const newHistoryScope = () => Date.now().toString(36) + '-' + (++nextEntry).toString(36) + '-' + Math.random().toString(36).slice(2);
function routeHash(route: Route) { return '#' + route.page.toLowerCase().replaceAll(' ', '-'); }
function writeBrowserEntry(trail: BrowserTrail, replace: boolean) {
  const current = trail.entries[trail.index];
  // Keep titles, selections, profile IDs and credentials out of browser history.
  // A history entry is only an opaque pointer into this mounted profile's memory.
  const state = { mediaHubNavigation: { scope: trail.scope, index: trail.index, entry: current.entry } };
  if (replace) window.history.replaceState(state, '', routeHash(current.route));
  else window.history.pushState(state, '', routeHash(current.route));
}
const kinds: Record<string, ServerKind> = { 'Live TV': 'live', Movies: 'movie', 'TV Shows': 'series' };
const names: Record<ServerItem['kind'], 'Live TV' | 'Movies' | 'TV Shows'> = { live: 'Live TV', movie: 'Movies', series: 'TV Shows', episode: 'TV Shows' };
const mediaKinds: Record<ServerItem['kind'], Media['kind']> = { live: 'Live TV', movie: 'Movies', series: 'TV Series', episode: 'TV Series' };
const defaultHomeColor = '#3b82f6';
const homeColorStorageKey = 'media-hub-home-color';
function routeFeature(route: Route): string {
  switch (route.page) {
    case 'Home': return 'home';
    case 'Live TV': case 'Catch-up': return 'live';
    case 'Movies': return 'movies';
    case 'TV Shows': return 'series';
    case 'YouTube': return 'youtube';
    case 'Search': return 'search';
    case 'Favorites': return 'favorites';
    case 'Watch History': return 'history';
    case 'Downloads': return 'downloads';
    case 'Settings': return 'settings';
    case 'Details': return route.item?.kind === 'movie' ? 'movies' : 'series';
    case 'Player':
      if (route.selection?.kind === 'live' || route.selection?.kind === 'catchup') return 'live';
      return route.item?.kind === 'movie' ? 'movies' : 'series';
  }
}
type ArtworkOptions = { detail?: boolean; catalogId?: string | null };
function logoArtwork(item: ServerItem) {
  return isTv && item.kind === 'live' && item.logo_available
    ? '/api/v1/artwork?' + new URLSearchParams({ kind: item.kind, id: item.id, logo_only: 'true' }) : undefined;
}
function artwork(grantId: string, item: ServerItem, { detail = false, catalogId }: ArtworkOptions = {}) {
  if(item.source==='local')return (isTv?'/artwork?':'/api/v1/artwork?')+new URLSearchParams({...(isTv?{grant:grantId}:{}),source:'local',kind:item.kind==='episode'?'series':item.kind,id:catalogId??item.id,role:'poster'});
  if (isTv) return item.artwork ? '/artwork?' + new URLSearchParams({ grant: grantId, url: item.artwork }) : undefined;
  // History uses episode watch IDs. The artwork endpoint takes the visible parent's catalog ID.
  const id = item.kind === 'episode' ? catalogId : (item.artwork || item.logo_available) && item.id;
  const kind = item.kind === 'episode' ? 'series' : item.kind;
  return id ? '/api/v1/artwork?' + new URLSearchParams({ kind, id, detail: String(detail) }) : undefined;
}
const media = (item: ServerItem, grantId: string, options?: ArtworkOptions): Media => ({
  id: itemKey(item.kind, item.id, item.source), title: item.title, kind: mediaKinds[item.kind],
  color: ['#374958', '#16465c', '#695441', '#48585f'][[...item.title].reduce((n, c) => n + c.charCodeAt(0), 0) % 4],
  meta: item.kind === 'live' ? item.title : item.watched ? 'Watched' : item.position > 0 ? 'Resume at ' + clock(item.position) : '',
  category: '',
  artwork: artwork(grantId, item, options),
  fallbackArtwork: logoArtwork(item),
});
const errorText = (error: unknown) => error instanceof Error ? error.message : 'Server operation failed';

function useLoad<T>(key: string, revision: number, load: (signal: AbortSignal) => Promise<T>, enabled = true, delay = 0) {
  const [result, setResult] = useState<{ key: string; value?: T; error?: string; errorStatus?: number; loading: boolean }>({ key, loading: enabled });
  const started = useRef(0);
  useLayoutEffect(() => {
    if (traceUi && started.current && result.key === key && !result.loading) {
      const start = started.current;
      started.current = 0;
      requestAnimationFrame(() => console.debug('media-hub read-to-frame ms', performance.now() - start));
    }
  }, [key, result]);
  const loader = useRef(load);
  loader.current = load;
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    setResult(old => ({ key, value: old.key === key ? old.value : undefined, loading: true }));
    if (traceUi) started.current = performance.now();
    const controller = new AbortController();
    const run = () => void loader.current(controller.signal).then(value => {
      if (active) setResult({ key, value, loading: false });
    }, error => {
      if (active) setResult(old => ({ key, value: old.key === key ? old.value : undefined, loading: false, error: errorText(error),
        errorStatus: error instanceof ServerError ? error.status : undefined }));
    });
    const cancel = deferBrowseRead(run, delay);
    return () => { active = false; cancel(); controller.abort(); };
  }, [key, revision, enabled, delay]);
  return result.key === key ? result : { key, loading: enabled };
}

function useSlowOperation(pending: boolean) {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    setSlow(false);
    if (!pending) return;
    const timer = window.setTimeout(() => setSlow(true), 3000);
    return () => window.clearTimeout(timer);
  }, [pending]);
  return pending && slow;
}

function Status({ result, retry, label = 'data', overlay }: { result: { value?: unknown; error?: string; loading: boolean; refreshing?: boolean }; retry: () => void; label?: string; overlay?: boolean }) {
  const pending = result.loading || !!result.refreshing;
  const slow = useSlowOperation(pending && !overlay);
  return result.error ? <p role="alert" className="connection-error">{result.error}{result.value !== undefined && ' Showing previously loaded data.'} <Button onClick={retry}>Retry</Button></p>
    : pending && overlay ? <RefreshIndicator label={label === 'data' ? undefined : `Refreshing ${label}`} />
    : pending && (result.value === undefined || slow) ? <p role="status" className="muted">{slow
      ? `Still waiting for ${label}. You can continue browsing.`
      : label === 'data' ? 'Loading…' : `Loading ${label}…`}</p> : null;
}

type Revisions = {
  catalog: number;
  counts: number;
  liveCatalog: number;
  movieCatalog: number;
  seriesCatalog: number;
  series: number;
  epg: number;
  archive: number;
  favorites: number;
  history: number;
  youtube: number;
  transfers: number;
  parental: number;
  portals: number;
  catalogScopes: Record<string, number>;
};

const initialRevisions: Revisions = {
  catalog: 0, counts: 0, liveCatalog: 0, movieCatalog: 0, seriesCatalog: 0,
  series: 0, epg: 0, archive: 0, favorites: 0, history: 0, youtube: 0, transfers: 0, parental: 0, portals: 0, catalogScopes: {},
};

function bumpAllRevisions(current: Revisions): Revisions {
  return {
    catalog: current.catalog + 1,
    counts: current.counts + 1,
    liveCatalog: current.liveCatalog + 1,
    movieCatalog: current.movieCatalog + 1,
    seriesCatalog: current.seriesCatalog + 1,
    series: current.series + 1,
    epg: current.epg + 1,
    archive: current.archive + 1,
    favorites: current.favorites + 1,
    history: current.history + 1,
    youtube: current.youtube + 1,
    transfers: current.transfers + 1,
    parental: current.parental + 1,
    portals: current.portals + 1,
    catalogScopes: current.catalogScopes,
  };
}

function applyEventTopics(current: Revisions, topics: Set<string>): Revisions {
  if (topics.has('resync') || topics.has('portals')) return bumpAllRevisions(current);
  const bumpCatalog = topics.has('catalog:local-library') || topics.has('catalog') || topics.has('parental');
  const catalogScopes = {...current.catalogScopes};
  const scoped = [...topics].filter(t=>t.startsWith('catalog:'));
  for(const t of scoped) {
    const key=t.slice(8);
    const kind=key.split(':')[0];
    catalogScopes[key]=(catalogScopes[key]??0)+1;
    if(key.includes(':')) {
      catalogScopes[kind+':*']=(catalogScopes[kind+':*']??0)+1;
    }
  }
  const bumpFavorites = topics.has('favorites');
  const bumpCatchup = topics.has('catchup');
  const bumpWatch = topics.has('watch');
  const bumpSeries = topics.has('series');
  return {
    catalog: current.catalog + (bumpCatalog || scoped.some(t=>t.split(':').length===2) ? 1 : 0),
    counts: current.counts + (bumpCatalog || bumpFavorites || scoped.length ? 1 : 0),
    liveCatalog: current.liveCatalog + (bumpCatalog || bumpFavorites || bumpCatchup ? 1 : 0),
    movieCatalog: current.movieCatalog + (bumpCatalog || bumpFavorites || bumpWatch ? 1 : 0),
    seriesCatalog: current.seriesCatalog + (bumpCatalog || bumpFavorites || bumpWatch || bumpSeries ? 1 : 0),
    series: current.series + (bumpCatalog || bumpFavorites || bumpWatch || bumpSeries ? 1 : 0),
    epg: current.epg,
    archive: current.archive + (topics.has('archive-guide') ? 1 : 0),
    favorites: current.favorites + (bumpCatalog || bumpFavorites || bumpWatch || bumpCatchup || scoped.length ? 1 : 0),
    history: current.history + (bumpCatalog || bumpFavorites || bumpWatch || bumpSeries || bumpCatchup || scoped.length ? 1 : 0),
    youtube: current.youtube + (topics.has('youtube') ? 1 : 0),
    transfers: current.transfers + (topics.has('transfers') ? 1 : 0),
    parental: current.parental + (topics.has('parental') ? 1 : 0),
    portals: current.portals,
    catalogScopes,
  };
}

function UpdateButton() {
  return isTv ? <Button onClick={checkForUpdates}>Check for app updates</Button> : null;
}

export function ServerApp({ bridge }: { bridge: ServerBridge }) {
  const [grants, setGrants] = useState<SavedGrant[]>([]);
  const [initialized, setInitialized] = useState(false);
  const [active, setActive] = useState(() => localStorage.getItem('media-hub-active-grant') ?? '');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [label, setLabel] = useState('');
  const [url, setUrl] = useState('');
  const [token, setToken] = useState('');
  const [legacyToken, setLegacyToken] = useState(!bridge.login);
  const [password, setPassword] = useState('');
  useDirectionalFocus();
  const browser = bridge.platform === 'browser';
  useLayoutEffect(() => {
    const platform = browser ? 'browser-client' : 'tv';
    document.documentElement.classList.add(platform);
    return () => document.documentElement.classList.remove(platform);
  }, [browser]);
  useEffect(() => {
    void bridge.list().then(setGrants, e => setError(errorText(e))).finally(() => { setLoading(false); setInitialized(true); });
  }, [bridge]);
  const selected = grants.find(grant => grant.id === active);
  function choose(id: string) {
    setActive(id);
    if (id) localStorage.setItem('media-hub-active-grant', id);
    else localStorage.removeItem('media-hub-active-grant');
  }
  function signInAgain(grant: SavedGrant) {
    setLabel(grant.label);
    setUrl(grant.url);
    setError('Your saved connection was signed out. Sign in again.');
    choose('');
  }
  async function add() {
    setError('');
    setLoading(true);
    try {
      const address = browser ? location.origin : url;
      const defaultLabel = () => {
        if (browser) return 'Media Hub';
        try { return new URL(url.trim()).hostname || 'Media Hub'; } catch { return 'Media Hub'; }
      };
      const connectionLabel = label.trim() || defaultLabel();
      const next = legacyToken || !bridge.login
        ? await bridge.save(connectionLabel, address, token)
        : await bridge.login(connectionLabel, address, password);
      setGrants(next);
      setToken('');
      setPassword('');
      const added = next.find(grant => !grants.some(old => old.id === grant.id));
      if (added) choose(added.id);
      setLabel('');
      setUrl('');
    } catch (e) { setError(errorText(e)); }
    finally { setLoading(false); }
  }
  useEffect(() => { if (!selected && !loading) restoreFocus(); }, [selected, loading]);
  if (!initialized) return <main className="connection-page"><p className="connection-status" role="status">Loading saved connections…</p></main>;
  if (selected) return <ProfileConnection key={selected.id} bridge={bridge} grant={selected} chooseGrant={() => choose('')} signInAgain={signInAgain} />;
  return <main className="connection-page">
    <section className="connection-card panel" aria-labelledby="connection-title">
      <header className="connection-header">
        <img src={logoUrl} alt="" width={48} height={48} />
        <h1 id="connection-title">Connect to Media Hub server</h1>
        <p className="muted">Use the credentials provided by your server administrator.</p>
      </header>
      {grants.length > 0 && <section className="saved-connections" aria-labelledby="saved-connections-title">
        <h2 id="saved-connections-title">Saved connections</h2>
        {grants.map(grant => <Row key={grant.id} title={grant.label} detail={grant.url} leading={<Server aria-hidden="true" />} open={() => choose(grant.id)}
          trailing={<Button disabled={loading} onClick={() => {
            setLoading(true);
            void bridge.remove(grant.id).then(setGrants, e => setError(errorText(e))).finally(() => setLoading(false));
          }}>Remove</Button>} />)}
      </section>}
      {loading && <p className="connection-status" role="status">Loading…</p>}
      {error && <p className="connection-error" role="alert"><CircleAlert aria-hidden="true" />{error}</p>}
      <form className="connection-form editor" onSubmit={event => { event.preventDefault(); void add(); }}>
        {grants.length > 0 && <h2>Add connection</h2>}
        <label>Connection label<input value={label} placeholder="Media Hub" onChange={event => setLabel(event.target.value)} /></label>
        {!browser && <label>Server HTTPS URL<input type="url" value={url} required placeholder="https://mediahub.example.net" onChange={event => setUrl(event.target.value)} /></label>}
        {bridge.login && <ConnectionOption checked={legacyToken} onChange={setLegacyToken}>Use legacy client token</ConnectionOption>}
        {legacyToken || !bridge.login ? <label>Client token<input type="password" autoComplete="off" value={token} required onChange={event => setToken(event.target.value)} /></label> :
          <label>Password<input type="password" autoComplete="current-password" required value={password} maxLength={256} onChange={event => setPassword(event.target.value)} /></label>}
        <Button primary className="connection-submit" type="submit" disabled={loading || (!browser && !url.trim()) || (legacyToken || !bridge.login ? !token.trim() : !password)}>
          Connect <ArrowRight aria-hidden="true" />
        </Button>
      </form>
      <UpdateButton />
    </section>
  </main>;
}

function ConnectionOption({ checked, onChange, children }: { checked: boolean; onChange: (checked: boolean) => void; children: string }) {
  return <label className="connection-option">
    <input type="checkbox" checked={checked} onChange={event => onChange(event.target.checked)} />
    <span className="connection-check" aria-hidden="true"><Check /></span>
    {children}
  </label>;
}

type ConnectionProps = {
  bridge: ServerBridge; grant: SavedGrant; chooseGrant: () => void; signInAgain: (grant: SavedGrant) => void;
};

function ProfileConnection(props: ConnectionProps) {
  const storageKey = 'media-hub-profile:' + props.grant.id;
  const [profileId, setProfileId] = useState<number | undefined>(() => {
    const id = Number(localStorage.getItem(storageKey));
    return Number.isSafeInteger(id) && id > 0 ? id : undefined;
  });
  const [unlockOnEntry, setUnlockOnEntry] = useState(false);
  const chooseProfile = (id?: number, unlock = false) => {
    setUnlockOnEntry(unlock);
    if (id === undefined) localStorage.removeItem(storageKey);
    else localStorage.setItem(storageKey, String(id));
    setProfileId(id);
  };
  // No route state, cached data or pending UI updates are reused across profiles.
  return <Connected key={profileId ?? 'default'} {...props} profileId={profileId} chooseProfile={chooseProfile} unlockOnEntry={unlockOnEntry} />;
}

function Connected({ bridge, grant, chooseGrant, signInAgain, profileId, chooseProfile, unlockOnEntry }: ConnectionProps & {
  profileId?: number; chooseProfile: (id?: number, unlock?: boolean) => void; unlockOnEntry: boolean;
}) {
  const api = useMemo(() => new ServerApi(bridge.transport(grant.id, profileId)), [bridge, grant.id, profileId]);
  const browserPlayback = bridge.platform === 'browser';
  const [allowHttpMedia, setAllowHttpMedia] = useState(false);
  const [route, setRoute] = useState<Route>(() => unlockOnEntry ? {page:'Settings',settingsTab:'Profile Management'} : {page:'Home'});
  const [unlockRequested, setUnlockRequested] = useState(unlockOnEntry);
  const consumeUnlock = useCallback(() => setUnlockRequested(false), []);
  const [entry, setEntry] = useState(() => ++nextEntry);
  const [revisions, setRevisions] = useState<Revisions>(initialRevisions);
  const loadArtwork=useMemo(()=>{
    const load=bridge.transport(grant.id,profileId).artwork;
    return load?((path:string,signal:AbortSignal)=>load(path,signal)):undefined;
  },[bridge,grant.id,profileId,revisions.parental,revisions.portals]);
  useEffect(()=>()=>clearArtworkScope(loadArtwork),[loadArtwork]);
  const [identityRevision, setIdentityRevision] = useState(0);
  const [online, setOnline] = useState<boolean | null>(null);
  const [notice, setNotice] = useState('');
  const retry = useCallback(() => {
    api.invalidate();setRevisions(current=>({...bumpAllRevisions(current),parental:current.parental,portals:current.portals}));
  }, [api]);
  const refreshTopic = useCallback((topic: string, item?: ServerEvent['item'],scope?:ServerEvent['catalog_scope']) => {
    api.invalidate(topic, item,scope??undefined);
    const key=topic==='catalog'&&scope?'catalog:'+scope.kind+(scope.category?':'+encodeURIComponent(scope.category):''):topic;
    setRevisions(current => applyEventTopics(current, new Set([key])));
  }, [api]);
  const playback = useMemo(() => new ServerPlayback(api, allowHttpMedia, browserPlayback,
    JSON.stringify([grant.id, profileId]), () => refreshTopic('watch')),
    [api, allowHttpMedia, browserPlayback, grant.id, profileId, refreshTopic]);
  useEffect(() => playback.recover(), [playback]);
  const remote = useMemo(() => bridge.remote ? new RemotePlaybackController(bridge.remote) : undefined, [bridge, grant.id, profileId]);
  const stack = useRef<NavigationEntry[]>([]);
  const browserTrail = useRef<BrowserTrail | null>(null);
  const resetBrowserHistory = useCallback((next: Route, id: number) => {
    if (!browserPlayback) return;
    const trail = { scope: newHistoryScope(), entries: [{ route: next, entry: id }], index: 0 };
    browserTrail.current = trail;
    writeBrowserEntry(trail, true);
  }, [browserPlayback]);
  useLayoutEffect(() => {
    if (!browserPlayback) return;
    resetBrowserHistory(route, entry);
    // The Connected component is remounted when its grant/profile changes.
    return () => { browserTrail.current = null; };
    // Initialize once per mounted profile, not on every route change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [browserPlayback, resetBrowserHistory]);
  const restore = useRef<ReturnType<typeof captureFocus> | undefined>(undefined);
  const enteringSection = useRef(false);
  const parentalChanged = useCallback((unlocked: boolean) => {
    api.invalidate();
    stack.current = [];
    restore.current = undefined;
    setRevisions(bumpAllRevisions);
    if (!unlocked) {
      const current = browserTrail.current?.entries[browserTrail.current.index];
      if (current) {
        // Do not allow Back/Forward to restore a protected item or its title after locking.
        const next: Route = current.route.page === 'Settings' ? current.route : { page: 'Home' };
        const id = current.route.page === 'Settings' ? current.entry : ++nextEntry;
        resetBrowserHistory(next, id);
        setEntry(id);
        setRoute(next);
      } else setRoute(previous => previous.page === 'Settings' ? previous : {page:'Home'});
    }
  }, [api, resetBrowserHistory]);
  useEffect(() => {
    const lock = () => { if (api.isAdultUnlocked()) { void api.lockAdult().catch(() => {}); api.clearAdultSession(); } };
    const restoreLocked = (event: PageTransitionEvent) => { if(event.persisted) parentalChanged(false); };
    window.addEventListener('pagehide', lock);
    window.addEventListener('pageshow', restoreLocked);
    return () => { window.removeEventListener('pagehide', lock); window.removeEventListener('pageshow', restoreLocked); lock(); };
  }, [api, parentalChanged]);
  const [profileOpen, setProfileOpen] = useState(false);
  const [mobileOpen, setMobileOpen] = useState(false);
  const [homeColor, setHomeColor] = useState(() => localStorage.getItem(homeColorStorageKey) || defaultHomeColor);
  const changeHomeColor = useCallback((color: string) => {
    setHomeColor(color);
    localStorage.setItem(homeColorStorageKey, color);
  }, []);
  useLayoutEffect(() => {
    document.documentElement.style.setProperty('--home-accent', homeColor);
  }, [homeColor]);
  const [pendingProfile, setPendingProfile] = useState<{id:number; unlock:boolean}>();
  const profileButton = useRef<HTMLButtonElement>(null);
  const profileMenu = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    if (!profileOpen) return;
    const trigger = profileButton.current;
    const menu = profileMenu.current;
    if (!trigger || !menu) return;
    function position() {
      const bounds = trigger!.getBoundingClientRect();
      menu!.style.left = `${bounds.left}px`;
      menu!.style.top = `${bounds.bottom}px`;
      menu!.style.width = `${bounds.width}px`;
      menu!.style.maxHeight = `${window.innerHeight - bounds.bottom - 8}px`;
    }
    position();
    if (!menu.open) menu.showModal();
    const target = menu.querySelector<HTMLButtonElement>('button[data-active-profile="true"]')
      ?? menu.querySelector<HTMLButtonElement>('button');
    target?.focus({ preventScroll: true });
    window.addEventListener('resize', position);
    return () => {
      window.removeEventListener('resize', position);
      if (menu.open) menu.close();
      if (trigger.isConnected) trigger.focus({ preventScroll: true });
    };
  }, [profileOpen]);
  const menuButton = useRef<HTMLButtonElement>(null);
  const info = useLoad('identity', identityRevision, async () => {
    const health = await api.health();
    if (health.api !== 1 || health.status !== 'ready') throw new Error('Unsupported or unavailable server');
    const [portals, profiles] = await Promise.all([api.portals(), api.profiles()]);
    const activePortal = portals.find(p => p.active) ?? portals[0];
    setAllowHttpMedia(!!activePortal?.allow_http_media);
    const profile = profileId === undefined ? profiles.find(p => p.default) ?? profiles[0] : profiles.find(p => p.id === profileId);
    if (!portals.length || !activePortal || !profile || profiles.some(p => p.account !== portals[0].id)) throw new Error('Invalid server grant scope');
    return { portal: activePortal, profile, profiles, serverVersion: health.version };
  });
  const resolvedProfile = info.value?.profile.id;
  useEffect(() => { if (remote && resolvedProfile !== undefined) return remote.connect(grant.id, resolvedProfile); }, [remote, grant.id, resolvedProfile]);
  const signedOut = info.errorStatus === 401;
  useEffect(() => {
    if (signedOut) signInAgain(grant);
  }, [grant, signedOut, signInAgain]);
  const refreshProfiles = () => setIdentityRevision(value => value + 1);
  function switchProfile(id: number, unlock = false) {
    if (pendingProfile !== undefined || id === info.value?.profile.id) return;
    setProfileOpen(false);
    void remote?.suspend();
    setPendingProfile({id,unlock});
    setRoute({ page: 'Home' }); // Unmount an active live preview before changing scope.
    setEntry(++nextEntry);
  }
  useEffect(() => {
    if (pendingProfile === undefined || route.page !== 'Home') return;
    let active = true;
    void playback.drain().then(async () => { if (api.isAdultUnlocked()) await api.lockAdult().catch(() => {}); if (active) chooseProfile(pendingProfile.id,pendingProfile.unlock); });
    return () => { active = false; };
  }, [pendingProfile, route.page, playback, api]);
  const currentPortal = useRef(info.value?.portal);
  currentPortal.current = info.value?.portal;
  const [checkingPortal, setCheckingPortal] = useState(false);
  useEffect(() => { void api.syncCatalog().catch(() => {}); }, [api]);
  // Refresh the selected profile only while its client is active. The server
  // deduplicates callers and checks scope freshness before contacting a portal.
  const activePortalId = info.value?.portal.id;
  useEffect(() => {
    if (resolvedProfile === undefined || !activePortalId || signedOut || pendingProfile !== undefined) return;
    let disposed = false;
    let generation = 0;
    let handle: string | undefined;
    const cancel = () => {
      generation++;
      const id = handle;
      handle = undefined;
      if (id) void api.cancelWatchNextRefresh(id).catch(() => {});
    };
    const refresh = () => {
      if (disposed || document.hidden) return;
      const current = ++generation;
      void api.refreshWatchNext().then(result => {
        if (disposed || generation !== current || document.hidden) {
          void api.cancelWatchNextRefresh(result.id).catch(() => {});
          return;
        }
        const previous = handle;
        handle = result.id;
        if (previous && previous !== handle) void api.cancelWatchNextRefresh(previous).catch(() => {});
      }, () => {});
    };
    const visibility = () => document.hidden ? cancel() : refresh();
    refresh();
    const timer = window.setInterval(refresh, 30 * 60 * 1000);
    document.addEventListener('visibilitychange', visibility);
    window.addEventListener('online', refresh);
    return () => {
      disposed = true;
      cancel();
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', visibility);
      window.removeEventListener('online', refresh);
    };
  }, [api, resolvedProfile, activePortalId, signedOut, pendingProfile, revisions.parental, online]);
  useEffect(() => {
    let timer: number | undefined;
    let disconnected = false;
    let connectedOnce = false;
    let checking: AbortController | undefined;
    const resetPortal = () => {
      checking?.abort();
      setCheckingPortal(false);
      api.clearAdultSession();
      lastLiveChannels.clear();
      parentalChanged(false);
      setIdentityRevision(value => value + 1);
    };
    const revalidate = async () => {
      checking?.abort();
      const controller = new AbortController();
      checking = controller;
      setCheckingPortal(true);
      try {
        const portals = await api.portals(controller.signal);
        if (controller.signal.aborted) return;
        const active = portals.find(p => p.active) ?? portals[0];
        const previous = currentPortal.current;
        if (!active || !previous || active.id !== previous.id || active.url !== previous.url ||
            active.catalog_generation !== previous.catalog_generation) {
          resetPortal();
          return;
        }
        setCheckingPortal(false);
        retry();
      } catch {
        if (!controller.signal.aborted) resetPortal();
      }
    };
    const pendingTopics = new Set<string>();
    const flushTopics = () => {
      timer = undefined;
      if (!pendingTopics.size) return;
      const topics = new Set(pendingTopics);
      pendingTopics.clear();
      setRevisions(current => applyEventTopics(current, topics));
    };
    const listener = (event: ServerEvent) => {
      if (event.topic === 'offline' || event.topic === 'unauthorized') {
        disconnected = true;
        setOnline(false);
        if (event.topic === 'unauthorized') setIdentityRevision(value => value + 1);
        return;
      }
      if (event.topic === 'resync') {
        setOnline(true);
        if (!connectedOnce && !disconnected && !currentPortal.current) {
          setIdentityRevision(value => value + 1);
          connectedOnce = true;
          return;
        }
        connectedOnce = true;
        if (disconnected) {
          setIdentityRevision(value => value + 1); // A restarted server may be running a different version.
          void api.syncCatalog().catch(() => {});
        }
        disconnected = false;
        // A reconnect or dropped event may have skipped a provider replacement.
        if (timer !== undefined) window.clearTimeout(timer);
        timer = undefined;
        pendingTopics.clear();
        void revalidate();
        return;
      }
      connectedOnce = true;
      setOnline(true);
      if (event.topic === 'parental') {
        if (api.isAdultUnlocked()) { api.clearAdultSession(); parentalChanged(false); return; }
      }
      if (event.topic === 'portals') {
        resetPortal();
        return;
      }
      if (event.topic === 'profiles') { setIdentityRevision(value => value + 1); return; }
      api.invalidate(event.topic, event.item, event.catalog_scope);
      const scope=event.catalog_scope;
      pendingTopics.add(event.topic==='catalog' && scope ? 'catalog:'+scope.kind+(scope.category?':'+encodeURIComponent(scope.category):'') : event.topic);
      if (timer === undefined) timer = window.setTimeout(flushTopics, 250);
    };
    const unsubscribe = bridge.subscribe(listener);
    void bridge.connectEvents(grant.id, profileId).catch(() => setOnline(false));
    return () => {
      checking?.abort();
      unsubscribe();
      if (timer !== undefined) window.clearTimeout(timer);
      void bridge.disconnectEvents().catch(() => {});
    };
  }, [api, bridge, grant.id, profileId, retry, parentalChanged]);
  const directionalRoute = useRef(false);
  const siblingRun = useRef(false);
  useEffect(() => {
    const leaveSidebar = (event: FocusEvent) => {
      if (!(event.target instanceof HTMLElement) || !event.target.closest('.sidebar nav')) siblingRun.current = false;
    };
    document.addEventListener('focusin', leaveSidebar);
    return () => document.removeEventListener('focusin', leaveSidebar);
  }, []);
  const go = useCallback((next: Route, fromSidebar = false, automatic = false) => {
    const coalesce = automatic && siblingRun.current;
    siblingRun.current = automatic;
    directionalRoute.current = automatic;
    const previousFocus = selectionOrigin() ?? captureFocus();
    const id = ++nextEntry;
    const trail = browserTrail.current;
    if (trail) {
      if (coalesce) {
        trail.entries.splice(trail.index, Infinity, { route: next, entry: id });
        writeBrowserEntry(trail, true);
      } else {
        trail.entries[trail.index].focus = previousFocus;
        trail.entries.splice(trail.index + 1, Infinity, { route: next, entry: id });
        trail.index++;
        writeBrowserEntry(trail, false);
      }
    } else if (coalesce) {
      // The previous sibling selection already recorded its origin.
    } else if (fromSidebar && next.page === 'Home' && !automatic) {
      stack.current = [];
    } else {
      stack.current.push({ route, entry, focus: previousFocus });
    }
    setEntry(id);
    restore.current = undefined;
    enteringSection.current = fromSidebar && !automatic;
    setRoute(next);
  }, [route, entry]);
  useEffect(() => {
    if (!browserPlayback) return;
    function pop(event: PopStateEvent) {
      directionalRoute.current = false;
      siblingRun.current = false;
      const trail = browserTrail.current;
      if (!trail) return;
      window.dispatchEvent(new Event('media-hub-dismiss', { cancelable: true }));
      setProfileOpen(false);
      setMobileOpen(false);
      const target = event.state?.mediaHubNavigation;
      const record = target?.scope === trail.scope && Number.isSafeInteger(target.index)
        ? trail.entries[target.index] : undefined;
      if (!record || record.entry !== target.entry) {
        // Entries from a previous profile, a revoked unlock or a reloaded app
        // cannot restore old private route data.
        const next: Route = { page: 'Home' };
        const id = ++nextEntry;
        resetBrowserHistory(next, id);
        restore.current = undefined;
        enteringSection.current = true;
        setEntry(id);
        setRoute(next);
        return;
      }
      trail.entries[trail.index].focus = captureFocus();
      trail.index = target.index;
      restore.current = record.focus;
      enteringSection.current = !record.focus;
      setEntry(record.entry);
      setRoute(record.route);
    }
    window.addEventListener('popstate', pop);
    return () => window.removeEventListener('popstate', pop);
  }, [browserPlayback, resetBrowserHistory]);
  const replaceRoute = useCallback((next: Route) => {
    const id = ++nextEntry;
    const trail = browserTrail.current;
    if (trail) {
      trail.entries[trail.index] = { ...trail.entries[trail.index], route: next, entry: id };
      writeBrowserEntry(trail, true);
    }
    setEntry(id);
    restore.current = undefined;
    enteringSection.current = false;
    setRoute(next);
  }, []);
  const cyclingEpisode = useRef(false);
  const routeRef = useRef(route);
  routeRef.current = route;
  const cycleEpisode = useCallback(async (direction: -1 | 1) => {
    const current = routeRef.current;
    if (cyclingEpisode.current || current.page !== 'Player' || current.selection?.kind !== 'series' || !current.item) return;
    const selection = current.selection;
    cyclingEpisode.current = true;
    try {
      if (selection.source === 'local') {
        const details = await api.localDetails('series',selection.id);
        if (routeRef.current !== current) return;
        const episodes = details.seasons?.flatMap(s=>s.episodes.map(e=>({e,number:s.number}))) ?? [];
        const index = episodes.findIndex(({e})=>e.id===selection.episode && e.season===selection.season);
        const target = episodes[index+direction];
        if(index<0 || !target)return;
        replaceRoute({...current,item:{...current.item,title:details.title},
          selection:{kind:'series',source:'local',id:selection.id,season:target.e.season,episode:target.e.id},
          episode:episodeHeading(target.number,target.e.episode_start??target.e.number,target.e.title)});
        return;
      }
      const [series, show] = await Promise.all([
        api.series(selection.id),
        current.item.kind === 'series' ? Promise.resolve(current.item) : api.watch('series', selection.id).catch(() => undefined),
      ]);
      const latest = routeRef.current;
      if (latest.page !== 'Player' || latest.selection?.kind !== 'series' ||
          latest.selection.id !== selection.id || latest.selection.season !== selection.season ||
          latest.selection.episode !== selection.episode) return;
      const index = series.episodes.findIndex(ep => ep.season === selection.season && ep.id === selection.episode);
      if (index < 0) return;
      const target = series.episodes[index + direction];
      if (!target) return;
      const seasons = groupSeriesSeasons(series.episodes);
      const label = formatEpisodeLabel(seasons, target);
      replaceRoute({
        page: 'Player',
        item: show ?? { ...current.item, title: target.title },
        selection: { kind: 'series', id: selection.id, season: target.season, episode: target.id },
        episode: show ? label : undefined,
      });
    } catch (e) {
      setNotice(errorText(e));
    } finally {
      cyclingEpisode.current = false;
    }
  }, [api, replaceRoute]);
  const back = useCallback(() => {
    if (!window.dispatchEvent(new Event('media-hub-dismiss', { cancelable: true }))) return true;
    directionalRoute.current = false;
    siblingRun.current = false;
    enteringSection.current = false;
    const trail = browserTrail.current;
    if (trail) {
      if (trail.index > 0) { window.history.back(); return true; }
      if (route.page !== 'Home') {
        const next: Route = { page: 'Home' };
        const id = ++nextEntry;
        resetBrowserHistory(next, id);
        setEntry(id); setRoute(next); return true;
      }
      return false;
    }
    if (route.page === 'Home') { stack.current = []; return false; }
    const previous = stack.current.pop();
    if (previous) { restore.current = previous.focus; setEntry(previous.entry); setRoute(previous.route); return true; }
    setEntry(++nextEntry);
    setRoute({ page: 'Home' });
    return true;
  }, [route, resetBrowserHistory]);
  useLayoutEffect(() => {
    if (directionalRoute.current && !restore.current) return;
    if (enteringSection.current) {
      focusSection();
      if (info.value || route.page === 'Home') enteringSection.current = false;
      return;
    }
    const snapshot = restore.current;
    restore.current = undefined;
    if (snapshot || (!route.targetEpisode && !route.youtubeVideoId)) restoreFocus(snapshot);
    if (!snapshot) return;
    // The prior catalog may be loading asynchronously. Restore once its card
    // is present, unless the user has already resumed navigation.
    let observer: MutationObserver | undefined;
    const finish = () => { observer?.disconnect(); window.removeEventListener('keydown', finish); };
    observer = new MutationObserver(() => { if (restoreFocus(snapshot)) finish(); });
    if (!restoreFocus(snapshot)) {
      observer.observe(document.body, { childList: true, subtree: true });
      window.addEventListener('keydown', finish);
    }
    const timer = window.setTimeout(finish, 5000);
    return () => { finish(); window.clearTimeout(timer); };
  }, [route, !!info.value]);
  useEffect(() => {
    window.mediaHubBack = back;
    const handle = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !event.defaultPrevented && !document.fullscreenElement && back()) {
        event.preventDefault();
        return;
      }
      if (!event.ctrlKey && !event.metaKey && event.key === '/' && route.page !== 'Player' &&
          !document.querySelector('dialog[open]') && !(event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement)) {
        event.preventDefault();
        go({ page: 'Search' }, true);
      }
    };
    window.addEventListener('keydown', handle);
    return () => { delete window.mediaHubBack; window.removeEventListener('keydown', handle); };
  }, [back, go, route.page]);
  useBackLayer(mobileOpen && !profileOpen, () => { setMobileOpen(false); menuButton.current?.focus(); });
  useBackLayer(profileOpen, () => setProfileOpen(false));
  useEffect(() => { setMobileOpen(false); setProfileOpen(false); }, [entry]);
  const open = (item: ServerItem, targetEpisode?: { season: string; episode: string }) => {
    if (item.kind === 'live') go({ page: 'Live TV', item, liveCategory: route.page === 'Favorites' ? 'favorites' : undefined });
    else if (item.kind === 'movie' || item.kind === 'series') go({ page: 'Details', item, targetEpisode });
  };
  const play: Actions['play'] = (item, selection, episode, extra) => {
    if (item.kind === 'live' && (!selection || selection.kind === 'live')) {
      open(item);
      return;
    }
    if (!selection && item.kind !== 'movie' && item.kind !== 'live') { open(item); return; }
    if(item.source==='local'&&!selection){open(item);return;}
    if(item.source==='local') selection={...(selection??{kind:'movie' as const,id:item.id}),source:'local'};
    go({ page: 'Player', item, selection: selection ?? { kind: item.kind as 'live' | 'movie', id: item.id }, episode, ...extra });
  };
  remote?.configure({
    launch(selection, title, approval) {
      setProfileOpen(false);
      const item: ServerItem = { id: selection.id, kind: selection.kind === 'series' ? 'series' : 'movie', title,
        parent: null, added: null, favorite: false, watched: false, position: 0 };
      const next: Route = { page: 'Player', item, selection, remoteApproval: approval };
      if (routeRef.current.page === 'Player') replaceRoute(next); else go(next);
    },
    async close(id) {
      const current = routeRef.current;
      if (current.page !== 'Player' || (id && current.remoteApproval?.id !== id)) return;
      replaceRoute({ page: 'Home' });
      // React unmounts the existing playback source before its queued release is drained.
      await new Promise<void>(resolve => window.setTimeout(resolve, 50));
      await playback.drain();
    },
    drain: () => playback.drain(),
  });
  useEffect(() => { remote?.route(route.page === 'Live TV' || route.page === 'Catch-up' || route.page === 'YouTube' ||
    (route.page === 'Player' && route.selection?.kind !== 'movie' && route.selection?.kind !== 'series')); }, [remote, route.page, route.selection?.kind]);
  const [pendingFavorites, setPendingFavorites] = useState(new Map<string, boolean>());
  async function favorite(item: ServerItem) {
    if (item.kind === 'episode') return;
    const key = itemKey(item.kind, item.id, item.source);
    if (pendingFavorites.has(key)) return;
    setPendingFavorites(old => new Map(old).set(key, !item.favorite));
    try { await api.favorite(item.kind, item.id, !item.favorite,item.source); setNotice(''); refreshTopic('favorites', item); }
    catch (e) { setNotice(errorText(e)); }
    finally {
      setPendingFavorites(old => {
        const next = new Map(old);
        next.delete(key);
        return next;
      });
    }
  }
  // Keep temporary suggestions out of the browser's Back/Forward history.
  const homeReturn = useRef<{ route: Route; completion: Completion } | undefined>(undefined);
  useLayoutEffect(() => {
    if (route !== homeReturn.current?.route) homeReturn.current = undefined;
  }, [route]);
  function completed(completion: Completion) {
    const home: Route = { page: 'Home' };
    homeReturn.current = { route: home, completion };
    stack.current = [];
    replaceRoute(home);
  }
  const launch = useYouTubeLaunch({ api, bridge, grant }, entry, completed);
  const action = { launch, api, grantId: grant.id, revisions, retry, refreshTopic, open, play, favorite, playback, back, notice: setNotice, openDownloads: () => go({ page: 'Downloads' }) };
  const links = [['Home', House, 'home'], ['Live TV', Tv, 'live'], ['Catch-up', History, 'live'], ['Movies', Film, 'movies'], ['TV Shows', Clapperboard, 'series'], ['YouTube', Play, 'youtube'],
    ['Search', Search, 'search'], ['Favorites', Heart, 'favorites'], ['Watch History', Clock, 'history'], ['Downloads', House, 'downloads'], ['Settings', Settings, 'settings']] as const;
  const activeNav = route.page === 'Details' ? (route.item?.kind === 'movie' ? 'Movies' : 'TV Shows') : route.page;
  const prefScope = `${grant.id}:${info.value?.profile.id ?? profileId ?? 'default'}`;
  if (signedOut) return null;
  let content;
  if (!info.value && (route.page !== 'Home' || info.error)) content = <><Heading title="Server connection" />
    <Status result={info} retry={() => { setIdentityRevision(value => value + 1); retry(); }} /><Button onClick={chooseGrant}>Choose another connection</Button>{profileId !== undefined && <Button onClick={() => chooseProfile()}>Use default profile</Button>}</>;
  else switch (route.page) {
    case 'Home': content = <ServerHome completion={homeReturn.current?.route === route ? homeReturn.current.completion : undefined} {...action} bridge={bridge} grant={grant} openYouTube={(youtubeChannel, youtubeVideoId) => go({ page: 'YouTube', youtubeChannel, youtubeVideoId })} />; break;
    case 'YouTube': content = <ServerYouTube launch={launch} key={entry} initialChannel={route.youtubeChannel} initialVideoId={route.youtubeVideoId} api={api} grant={grant} bridge={bridge} revision={revisions.youtube} prefKey={`media-hub-browse:${prefScope}:youtube`} settings={() => go({ page: 'Settings', settingsTab: 'YouTube' })} />; break;
    case 'Live TV': case 'Movies': case 'TV Shows': content = <ServerBrowse key={JSON.stringify([route.page,prefScope,revisions.parental,revisions.portals])} {...action} kind={kinds[route.page]} prefKey={`media-hub-browse:${prefScope}:${kinds[route.page]}`} selected={route.item} initialCategory={route.liveCategory} deferPreview={directionalRoute.current}
      openCatchup={channel => go({ page: 'Catch-up', item: channel })} />; break;
    case 'Catch-up': content = <ServerCatchup key={JSON.stringify([prefScope,revisions.parental,revisions.portals])} {...action} initialChannel={route.item} prefKey={`media-hub-browse:${prefScope}:catchup`} />; break;
    case 'Details': content = route.item?.source==='local'?<LocalTitleDetails {...action} item={route.item} key={itemKey(route.item.kind, route.item.id, 'local')} episodeOrderKey={`media-hub-episode-order:${prefScope}`}/>:route.item && <ServerDetails key={`${itemKey(route.item.kind, route.item.id)}:${route.targetEpisode ? `${route.targetEpisode.season}:${route.targetEpisode.episode}` : ''}`} {...action} item={route.item} initialEpisode={route.targetEpisode} episodeOrderKey={`media-hub-episode-order:${prefScope}`} />; break;
    case 'Player': content = route.item && route.selection && <ServerVideo onEnded={selection => {
      if (selection.kind === 'series') completed(selection);
      else if (selection.kind === 'movie') completed({ kind: 'movie', id: selection.id });
      else if (route.savedKind === 'movie') completed({ kind: 'movie' });
      else if (route.savedKind === 'episode') completed({ kind: 'download', id: selection.id });
    }} key={route.remoteApproval?.id ?? route.selection.kind} playback={playback} remote={remote} remoteApproval={route.remoteApproval} selection={route.selection} title={route.item.title} episode={route.episode} subtitle={route.subtitle} footerTitle={route.footerTitle}
      goLive={route.goLiveItem ? () => go({ page: 'Live TV', item: route.goLiveItem }) : undefined} back={back}
      onCycle={route.selection.kind === 'series' ? direction => void cycleEpisode(direction) : undefined}
      backToHome={(browserTrail.current ? browserTrail.current.entries[browserTrail.current.index - 1] : stack.current.at(-1))?.route.page === 'Home'} />; break;
    case 'Search': case 'Favorites': case 'Watch History': content = <ServerList key={route.page} {...action} page={route.page} prefKey={`media-hub-browse:${prefScope}:favorites`} bridge={bridge} grant={grant} openChannel={channel=>go({page:'YouTube',youtubeChannel:channel})} />; break;
    case 'Downloads': content = <ServerDownloads {...action} />; break;
    case 'Settings': content = info.value && <ServerSettings openLibrary={root=>go({page:root.kind==='movie'?'Movies':'TV Shows',liveCategory:'local:'+root.id})} api={api} bridge={bridge} grant={grant} portal={info.value.portal.label} profile={info.value.profile} profiles={info.value.profiles} portalId={info.value.portal.id}
      choose={chooseGrant} switchProfile={switchProfile} refreshProfiles={refreshProfiles} initialTab={route.settingsTab} parentalChanged={parentalChanged} revisions={revisions} retry={retry} unlockRequested={unlockRequested} consumeUnlock={consumeUnlock} homeColor={homeColor} onChangeHomeColor={changeHomeColor} />; break;
    default: content = <><Heading title={route.page} /><Empty>Not available in A3.</Empty></>;
  }
  const feature = routeFeature(route);
  const mobileTitle = !info.value && (route.page !== 'Home' || info.error) ? 'Server connection'
    : route.page === 'Catch-up' ? 'Live TV / Catch-up'
    : route.page === 'Details' ? (route.item?.kind === 'movie' ? 'Movies' : 'TV Shows')
    : pageLabel(route.page);
  const mobileTitleFallback = mobileTitle === 'Live TV / Catch-up' ? 'Catch-up' : undefined;
  if (route.page === 'Player' && info.value) return <ArtworkLoader.Provider value={loadArtwork}><div data-feature={feature} inert={checkingPortal}><ViewEntry.Provider value={entry}>{content}</ViewEntry.Provider></div></ArtworkLoader.Provider>;
  return <ArtworkLoader.Provider value={loadArtwork}><div data-feature={feature} className={'shell server-shell page-' + route.page.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '')}>
    <aside data-feature="home" className={`sidebar ${mobileOpen ? 'mobile-open' : ''}`}><SidebarBrand mobileTitle={mobileTitle} mobileTitleFallback={mobileTitleFallback}>
      {bridge.platform === 'browser' && <IconButton ref={menuButton} className="mobile-menu" label={mobileOpen ? 'Close navigation' : 'Open navigation'}
        aria-expanded={mobileOpen} onClick={() => setMobileOpen(!mobileOpen)}>{mobileOpen ? <X /> : <Menu />}</IconButton>}
    </SidebarBrand>
      <div className="sidebar-body"><div className="profile-control">
        <Button ref={profileButton} aria-haspopup="dialog" aria-expanded={profileOpen} onClick={() => setProfileOpen(!profileOpen)}><span className="avatar" aria-hidden="true"><User /></span><strong>{info.value?.profile.name ?? grant.label}</strong><ChevronDown /></Button>
        {profileOpen && <dialog ref={profileMenu} className="profile-popover panel" aria-label="Profile menu"
          onCancel={event => { event.preventDefault(); setProfileOpen(false); }}
          onClick={event => { if (event.target === event.currentTarget) setProfileOpen(false); }}
          onKeyDown={event => {
            if (event.key !== 'Tab') return;
            const buttons = event.currentTarget.querySelectorAll('button');
            const first = buttons[0];
            const last = buttons[buttons.length - 1];
            if (!first || !last || document.activeElement !== (event.shiftKey ? first : last)) return;
            event.preventDefault();
            (event.shiftKey ? last : first).focus();
          }}>
          {info.value?.profiles.map(profile => <Button key={profile.id} primary={profile.id === info.value?.profile.id} data-active-profile={profile.id === info.value?.profile.id} onClick={() => {
            if (profile.id === info.value?.profile.id) setProfileOpen(false);
            else switchProfile(profile.id);
          }}>{profile.name}</Button>)}
          <Button onClick={() => { setProfileOpen(false); go({ page: 'Settings', settingsTab: 'Profile Management' }, true); }}><Users />Manage profiles</Button>
          <Button onClick={() => { setProfileOpen(false); chooseGrant(); }}>Choose connection</Button>
        </dialog>}
      </div><nav aria-label="Main navigation">{links.map(([page, Icon, linkFeature]) => <a key={page} data-navigation="select-on-focus" data-nav-child={page === 'Catch-up' ? 'live' : undefined} data-focus-id={'nav:' + page} data-feature={linkFeature} href={browserPlayback ? routeHash({ page }) : '#' + page} aria-current={activeNav === page ? 'page' : undefined} onClick={event => {
        event.preventDefault(); setProfileOpen(false); setMobileOpen(false);
        if (route.page === page && !route.item && !route.youtubeChannel && !route.settingsTab) {
          if (page === "Live TV" && !isDirectionalSelection()) focusSection();
          return;
        }
        go({ page }, true, isDirectionalSelection());
      }}>{linkFeature === 'downloads' ? <DownloadGlyph /> : <Icon />}<span>{pageLabel(page)}</span></a>)}</nav>
      <div className="connection"><span className={online ? 'good' : 'muted'} aria-hidden="true">●</span><div className="connection-label">
        <div>{online ? 'Server connected' : online === false ? 'Server offline' : 'Connecting…'}</div>
        {online && info.value?.serverVersion && <small className="server-version">v{info.value.serverVersion}</small>}
      </div></div></div>
    </aside>
    <main id="content" inert={checkingPortal}><div className="route-view">{notice && <p role="alert">{notice} <Button onClick={() => setNotice('')}>Dismiss</Button></p>}<ViewEntry.Provider value={entry}><FavoriteState.Provider value={pendingFavorites}><div key={entry}>{traceUi ? <Profiler id="screen" onRender={(_, phase, duration) => console.debug('media-hub render ms', phase, duration)}>{content}</Profiler> : content}</div></FavoriteState.Provider></ViewEntry.Provider></div></main>
  </div></ArtworkLoader.Provider>;
}

const FavoriteState = createContext(new Map<string, boolean>());
function useFavoriteState() {
  const pending = useContext(FavoriteState);
  return (item: ServerItem) => pending.get(itemKey(item.kind, item.id, item.source)) ?? item.favorite;
}

type Actions = { launch: LaunchVideo; api: ServerApi; grantId: string; revisions: Revisions; retry: () => void; refreshTopic: (topic: string, item?: ServerEvent['item'],scope?:ServerEvent['catalog_scope']) => void; open: (item: ServerItem, targetEpisode?: { season: string; episode: string }) => void;
  play: (item: ServerItem, selection?: Selection, episode?: string, extra?: { savedKind?: Transfer['kind']; goLiveItem?: ServerItem; footerTitle?: string; subtitle?: string }) => void; favorite: (item: ServerItem) => void;
  playback: ServerPlayback; back: () => boolean; notice: (message: string) => void; openDownloads: () => void };

function ItemCard({ item, grantId, catalogId, open, favorite, onHold, remoteInfo, caption, progress, episodePreview }: {
  item: ServerItem; grantId: string; catalogId?: string | null; open: () => void; remoteInfo?: () => void; favorite?: () => void; onHold?: () => void;
  caption?: string | null; progress?: number; episodePreview?: EpisodePreview;
}) {
  const isFavorite = useFavoriteState();
  const [menu, setMenu] = useState(false);
  const close = () => setMenu(false);
  useBackLayer(menu, close);
  return <><Card item={media(item, grantId, { catalogId })} open={open} active={isFavorite(item)} portalFavorite={item.portal_favorite}
    caption={caption} progress={progress} watched={item.watched} episodePreview={episodePreview}
    remoteFavorite={favorite} remoteInfo={remoteInfo ?? onHold ?? (item.kind === "movie" || item.kind === "series" ? open : undefined)}
    passiveFavorite={!!favorite} onHold={onHold ?? (favorite ? () => setMenu(true) : undefined)} />
    {menu && <ActionDialog title={item.title} subtitle={item.kind === 'live' ? 'Live TV' : item.kind === 'movie' ? 'Movie' : 'TV show'} close={close} actions={[
      { label: item.favorite ? 'Remove from favourites' : 'Add to favourites', remoteColor: "yellow", primary: true, run: () => { close(); favorite?.(); } },
    ]} />}</>;
}

function ServerHome({ bridge, grant, completion, openYouTube, ...actions }: Actions & {
  completion?: Completion;
  bridge: ServerBridge; grant: SavedGrant; openYouTube: (channel?: YouTubeChannel, videoId?: string) => void;
}) {
  const [selected, setSelected] = useState<YouTubeVideo>();
  const launching = useRef(false);
  useBackLayer(!!selected, () => setSelected(undefined));
  const [dismissed, setDismissed] = useState(false);
  const continuation = dismissed ? undefined : completion;
  const live = useLoad('home-live', actions.revisions.history, () => actions.api.history('live'));
  async function history(view: 'resume' | 'next') {
    // Player cleanup queues the final checkpoint before Home mounts.
    if (completion && completion.kind !== 'youtube') await actions.playback.drain();
    const after = continuation?.kind === 'series' ? { after_series: continuation.id,...('source' in continuation&&continuation.source==='local'?{after_source:'local'}:{}) }
      : continuation?.kind === 'download' ? { after_download: continuation.id } : undefined;
    return actions.api.history(view, view === 'next' ? after : undefined);
  }
  const resume = useLoad('home-resume', actions.revisions.history, () => history('resume'));
  const next = useLoad('home-next', actions.revisions.history, () => history('next'));
  const queue = useLoad('youtube-home', actions.revisions.youtube, async () => {
    const status = await actions.api.youtubeStatus();
    if (!status?.connected) return { items: [], connected: false };
    const channel = continuation?.kind === 'youtube' && !continuation.playlist ? continuation.video.channel_id : undefined;
    return { ...await actions.api.youtubeQueue(channel ?? undefined), connected: true };
  });
  const playlist = completion?.kind === 'youtube' ? completion.playlist : undefined;
  const tail = useLoad('playlist-next', 0, async () => {
    let remaining = playlist;
    while (remaining && !remaining.items.length && remaining.next) {
      const page = await actions.api.youtubePlaylistItems(remaining.id, remaining.next);
      if (page.next === remaining.next && !page.items.length) return;
      remaining = { id: remaining.id, ...page };
    }
    return remaining;
  }, !!playlist);
  const successor = !dismissed && queue.value?.connected ? tail.value?.items[0] : undefined;
  const videos = queue.value?.items.filter(video => video.id !== successor?.id) ?? [];
  if (successor) videos.unshift(successor);
  const pendingFocus = useRef(completion);
  useEffect(() => {
    if (!pendingFocus.current) return;
    const cancel = () => { pendingFocus.current = undefined; };
    window.addEventListener('keydown', cancel);
    window.addEventListener('pointerdown', cancel);
    return () => {
      window.removeEventListener('keydown', cancel);
      window.removeEventListener('pointerdown', cancel);
    };
  }, []);
  useEffect(() => {
    const target = pendingFocus.current;
    if (!target) return;
    function focus(shelf: string, id: string) {
      const card = document.querySelector<HTMLElement>(`.home [aria-label="${shelf}"] .card-link[data-focus-id="${CSS.escape(id)}"]`);
      if (!card) return false;
      card.focus({ preventScroll: true });
      if (document.activeElement !== card) return false;
      card.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      pendingFocus.current = undefined;
      return true;
    }
    if (target.kind === 'movie') {
      if (resume.loading) return;
      const row = resume.value?.find(({ item }) => item.kind !== 'movie' || item.id !== target.id);
      if (row && focus('Continue Watching', itemKey(row.item.kind, row.item.id, row.item.source))) return;
    }
    if (target.kind === 'youtube') {
      if (queue.loading || tail.loading) return;
      const video = successor ?? (!playlist && target.video.channel_id
        ? videos.find(v => v.automatic_next && v.channel_id === target.video.channel_id && v.id !== target.video.id)
          ?? videos.find(v => v.channel_id === target.video.channel_id && v.id !== target.video.id) : undefined);
      if (video && focus('Watch Next', 'youtube:' + video.id)) return;
    }
    if (next.loading) return;
    const rows = next.value ?? [];
    const row = target.kind === 'series'
      ? rows.find(r => r.catalog_id === target.id && (r.episode?.[1] !== target.season || r.episode?.[2] !== target.episode))
        ?? rows.find(r => r.catalog_id !== target.id)
      : rows[0];
    if (row && focus('Watch Next', itemKey(row.item.kind, row.item.id, row.item.source))) return;
    if (queue.loading) return;
    const fallback = videos.find(v => target.kind !== 'youtube' || v.id !== target.video.id);
    if (fallback) focus('Watch Next', 'youtube:' + fallback.id);
  });
  function launch(video: YouTubeVideo) {
    const list = tail.value;
    return actions.launch(video, list && video === successor ? { ...list, items: list.items.slice(1) } : undefined);
  }
  function openVideo(video: YouTubeVideo) {
    if (launching.current) return;
    launching.current = true;
    actions.notice('');
    void launch(video)
      .then(() => actions.refreshTopic('youtube'), e => actions.notice(errorText(e)))
      .finally(() => { launching.current = false; });
  }
  function hideShow(id: string) {
    if (completion?.kind === 'download' || (completion?.kind === 'series' && completion.id === id)) setDismissed(true);
  }
  const cards = videos.map(video => <Card key={'youtube:' + video.id} item={{
    id: 'youtube:' + video.id, title: video.title, kind: 'YouTube', color: '#374958',
    meta: video.channel, category: video.channel,
    artwork: video.artwork ? (bridge.platform === 'android' ? '/artwork?' + new URLSearchParams({ grant: grant.id, url: video.artwork }) : video.artwork) : undefined,
  }} watched={!!video.watched} caption={video === successor ? 'Next in playlist' : `${video.channel} · New upload`} open={() => openVideo(video)} onHold={() => setSelected(video)} />);
  return <div className="home"><Heading title="Home" />
    <HomeShelf {...actions} result={live} view="live" title="Recently Opened Channels" />
    <HomeShelf {...actions} result={resume} view="resume" title="Continue Watching" />
    <HomeShelf {...actions} result={next} onHide={hideShow} view="next" title="Watch Next" extra={cards} extraCount={cards.length} />
    {queue.value?.partial && <p role="status">Some YouTube uploads are unavailable. <Button onClick={() => actions.refreshTopic('youtube')}>Retry</Button></p>}
    {tail.error && <p role="alert">Next playlist video unavailable: {tail.error}</p>}
    {queue.error && <p role="alert">YouTube Watch Next unavailable: {queue.error} <Button onClick={() => actions.refreshTopic('youtube')}>Retry</Button></p>}
    {selected && <VideoDetails api={actions.api} launch={launch} video={selected} close={() => setSelected(undefined)} queued
      onGoToVideo={() => {
        const channel = selected.channel_id ? { id: selected.channel_id, title: selected.channel } : undefined;
        const videoId = selected.id;
        setSelected(undefined);
        openYouTube(channel, videoId);
      }}
      queueChanged={() => { if (selected === successor || (completion?.kind === 'youtube' && completion.video.channel_id === selected.channel_id)) setDismissed(true); actions.refreshTopic('youtube'); }} />}
  </div>;
}

// Prefer the standalone episode title so separators in the series name are harmless.
function episodeHeading(season?:string|number|null, episode?:string|number|null, title='') {
  const part = (prefix:string,n?:string|number|null) => /^\d+$/.test(String(n)) ? prefix+String(n).padStart(2,'0') : '';
  const code = part('S',season)+part('E',episode);
  if (!code) return title;
  const rest = !part('E',episode) ? title : title.replace(/^(?:S\d+\s*E\d+|(?:Episode|Ep\.?|E)\s*\d+)\b[.\s·:-]*/i,'');
  return rest ? code+' · '+rest : code;
}

function homeEpisodeInfo(row: HistoryRow): EpisodePreview | undefined {
  if (row.item.kind !== 'episode') return undefined;
  const info = episodeInfo(row.episode_title ?? row.item.title.split(' · ').slice(1).join(' · '), row.episode?.[3]?.trim());
  if(info) info.label=episodeHeading(row.season_number,row.episode?.[3],info.label);
  return info;
}

function episodeInfo(raw: string, number?: string): EpisodePreview | undefined {
  const [heading, second = '', ...description] = raw.split('|');
  const label = heading.trim() || (number ? 'Episode ' + number : '');
  let date = second.trim();
  let synopsis = description.join('|').trim();
  // Some portals omit the empty date slot rather than returning "heading||synopsis".
  // A lone second field is a date only if it resembles a calendar date.
  if (!description.length && date && !/^(?:(?:mon|tue|wed|thu|fri|sat|sun)[a-z]*\b|(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\b\.?\s+\d|\d{1,4}[-/.]\d|\d{1,2}\s+[a-z]{3,})/i.test(date)) {
    synopsis = date;
    date = '';
  }
  return label || date || synopsis ? { label, date, synopsis } : undefined;
}

function homeCardCaption(view: 'live' | 'resume' | 'next', row: HistoryRow): string | undefined {
  const { item, episode } = row;
  if (view === 'resume') {
    const pct = item.progress != null && item.progress > 0 && item.progress < 1 ? `${Math.round(item.progress * 100)}%` : undefined;
    if (item.kind === 'episode') {
      const epPart = episodeHeading(row.season_number,episode?.[3]) || (item.title.includes(' · ') ? item.title.split(' · ').slice(1).join(' · ') : 'Episode');
      return pct ? `${epPart} · ${pct}` : item.position > 0 ? `${epPart} · ${clock(item.position)}` : epPart;
    }
    if (item.kind === 'movie') {
      const head = item.year ?? 'Movie';
      return pct ? `${head} · ${pct}` : item.position > 0 ? `${head} · ${clock(item.position)}` : head;
    }
  }
  if (view === 'next' && item.kind === 'episode') {
    const epPart = homeEpisodeInfo(row)?.label || (episode?.[3] ? `E${episode[3]}` : 'Episode');
    return `Next: ${epPart}`;
  }
  return undefined;
}

function HomeShelf({ api, grantId, revisions, result, onHide, retry, refreshTopic, open, play, favorite, notice, view, title, extra, extraCount = 0 }: Actions & {
  onHide?: (id: string) => void; result: ReturnType<typeof useLoad<HistoryRow[]>>; view: 'live' | 'resume' | 'next'; title: string; extra?: ReactNode; extraCount?: number;
}) {
  const [menu, setMenu] = useState<HistoryRow>();
  const [infoItem, setInfoItem] = useState<HistoryRow>();
  useBackLayer(!!infoItem, () => setInfoItem(undefined));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const close = () => setMenu(undefined);
  useBackLayer(!!menu, close);
  async function markWatched(row: HistoryRow) {
    setSaving(true);
    setError('');
    try {
      if (row.item.kind === 'movie') await api.markMovie(row.item.id, true,row.item.source);
      else if(row.item.source==='local'&&row.episode&&row.catalog_id)await api.localMark('episode',row.catalog_id,true,row.episode[1],row.episode[2]);
      else if (row.episode && row.catalog_id) await api.markEpisode(row.catalog_id, row.episode[1], row.episode[2], true);
      close();
      refreshTopic('watch', row.catalog_id ? { kind: 'series', id: row.catalog_id } : row.item);
    } catch (error) {
      setError(errorText(error));
    } finally {
      setSaving(false);
    }
  }
  async function dismiss(row: HistoryRow) {
    setSaving(true);
    try {
      await api.dismissResume(row);
      close();
      refreshTopic('watch');
    } catch (e) { setError(errorText(e)); }
    finally { setSaving(false); }
  }
  async function clearLiveHistory(row: HistoryRow) {
    setSaving(true); setError('');
    try { await api.clearLiveHistory(row.item.id); close(); refreshTopic('watch', row.item); }
    catch (e) { setError(errorText(e)); }
    finally { setSaving(false); }
  }
  async function changeNext(row: HistoryRow, action: 'hide' | 'latest') {
    if (!row.catalog_id) return;
    setSaving(true); setError('');
    try { await api.changeWatchNext(row.catalog_id, action,row.item.source); if (action === 'hide') onHide?.(row.catalog_id); close(); refreshTopic('watch', { kind: 'series', id: row.catalog_id }); }
    catch (e) { setError(errorText(e)); }
    finally { setSaving(false); }
  }
  return <><Shelf title={title} showEpisodePreview={view !== 'live' && !menu && !infoItem}>{(!result.value?.length || result.error || result.loading) && <Status result={result} retry={retry} label={title} overlay />}{result.value?.length
      ? result.value.map(row => <ItemCard key={itemKey(row.item.kind, row.item.id, row.item.source)} item={row.item} grantId={grantId} catalogId={row.catalog_id}
        progress={view === 'resume' && row.item.progress != null && row.item.progress > 0 && row.item.progress < 1 ? row.item.progress : undefined}
        caption={homeCardCaption(view, row)}
        episodePreview={view !== 'live' ? homeEpisodeInfo(row) : undefined}
        favorite={row.item.kind !== 'episode' ? () => favorite(row.item) : undefined}
        remoteInfo={row.item.kind === 'movie' || row.item.kind === 'series' ? () => setInfoItem(row) : undefined}
        onHold={(row.item.kind !== 'episode' || (row.episode && row.catalog_id)) ? () => {
          setError('');
          setMenu(row);
        } : undefined} open={() => {
          if (row.item.kind === 'episode' && row.episode) {
            const [, season, episode] = row.episode;
            if (!row.catalog_id) { notice('Series is not available in the visible catalog'); return; }
            play(
              { ...row.item, title: row.item.title.split(' · ')[0] },
              { kind: 'series', id: row.catalog_id, season, episode, ...(row.item.source === 'local' ? { source: 'local' as const } : {}) },
              homeEpisodeInfo(row)?.label
            );
          } else if (row.item.kind === 'live' || (view === 'resume' && row.item.kind === 'movie')) play(row.item);
          else open(row.item);
        }} />)
      : !result.loading && !result.error && !extraCount && <Empty>No titles yet</Empty>}{extra}</Shelf>
    {infoItem && <CatalogTitleInformation item={{ ...infoItem.item, id: infoItem.catalog_id ?? infoItem.item.id }}
      api={api} grantId={grantId} revision={revisions.catalog} close={() => setInfoItem(undefined)} />}
    {menu && <ActionDialog title={menu.item.title}
      subtitle={menu.item.kind === 'live' ? 'Live TV · Recently opened' : (menu.item.kind === 'movie' ? 'Movie' : 'TV show') + ' · ' + title}
      close={close} error={error} busy={saving} actions={[
        ...((menu.item.kind === 'episode' || (menu.item.kind === 'movie' && view === 'resume')) ? [{
          label: view === 'next' ? 'Mark current episode as watched' : 'Mark as watched', primary: true, run: () => void markWatched(menu),
        }] : []),
        ...(view !== 'live' && menu.item.kind === 'movie' ? [{
          label: 'Go to movie', run: () => { close(); open(menu.item); },
        }] : []),
        ...(view !== 'live' && menu.item.kind === 'episode' && menu.catalog_id ? [{
          label: 'Go to episode', run: () => {
            const targetEpisode = menu.episode ? { season: menu.episode[1], episode: menu.episode[2] } : undefined;
            const seriesItem: ServerItem = { id: menu.catalog_id!, kind: 'series', title: menu.item.title.split(' · ')[0], parent: null, added: null, favorite: menu.item.favorite, watched: false, position: 0 };
            close();
            open(seriesItem, targetEpisode);
          },
        }] : []),
        ...(view === 'live' ? [{ label: 'Remove from Recently Opened Channels', run: () => void clearLiveHistory(menu) }] : []),
        ...(view === 'resume' ? [{ label: 'Remove from Continue Watching', run: () => void dismiss(menu) }] : []),
        ...(view === 'next' && menu.catalog_id ? [
          { label: 'Mark latest as watched', run: () => void changeNext(menu,'latest') },
          { label: 'Remove from Watch Next', run: () => void changeNext(menu,'hide') },
        ] : []),
        ...(menu.item.kind !== 'episode' ? [{
          label: menu.item.favorite ? 'Remove from favourites' : 'Add to favourites',
          primary: menu.item.kind === 'live', run: () => { favorite(menu.item); close(); },
        }] : []),
      ]} />}</>;
}

function LivePreviewPanel({ api, channel, playback, full, openFullscreen, exitFullscreen, back, cycle, revisions, retry, capabilities, notice, openDownloads, openCatchup, favorite }: {
  api: ServerApi; channel: ServerItem; playback: ServerPlayback; full: boolean;
  openFullscreen: (button?: HTMLElement | null) => void; exitFullscreen: () => void; back?: () => boolean;
  cycle: (direction: -1 | 1, preserveButton?: boolean) => void;
  revisions: Revisions; retry: () => void; capabilities: { value?: Record<string, boolean | number> };
  notice: (message: string) => void; openDownloads: () => void; openCatchup: (channel: ServerItem) => void;
  favorite: (item: ServerItem) => void;
}) {
  const isFavorite = useFavoriteState();
  const [guideProgram, setGuideProgram] = useState<{ channelId: string; title: string } | null>(null);
  const onGuideProgram = useCallback((channelId: string, title?: string) => {
    setGuideProgram(title ? { channelId, title } : null);
  }, []);
  return <ServerVideo playback={playback} back={back} selection={{ kind: 'live', id: channel.id }} title={channel.title}
    live={{
      full,
      currentProgram: guideProgram?.channelId === channel.id ? guideProgram.title : undefined,
      openFullscreen: button => openFullscreen(button),
      exitFullscreen,
      cycle,
      guide: <GuideView api={api} id={channel.id} revision={revisions.epg} retry={retry} onCurrentChange={onGuideProgram} />,
      actions: <>
        {channel.catchup && <IconButton className="detail-icon-action" label="Catch-up" onClick={() => openCatchup(channel)}><History /></IconButton>}
        {capabilities.value?.transfers === true && <TransferButton api={api} selection={{ kind: 'live', id: channel.id }}
          label="Start recording" notice={notice} after={openDownloads} />}
        <Favorite keyboard title={channel.title} active={isFavorite(channel)} action={() => favorite(channel)} />
      </>,
    }} />;
}

// Pagination is separate from catalog identity. Keep mounted cards while the
// next page is fetched, and only request offsets not already loaded.
const catalogPageSize = 100;
type CatalogPages = { key: string; revision: number; value?: ServerItem[]; offset: number; done: boolean; loading: boolean; error?: string };
function useCatalogPages(key: string, revision: number, limit: number, cached: (offset: number) => boolean, load: (offset: number, signal: AbortSignal) => Promise<ServerItem[]>, enabled = true) {
  const [state, setState] = useState<CatalogPages>({ key, revision, offset: 0, done: false, loading: true });
  const latest = useRef(state);
  const snapshots=useRef(new Map<string,CatalogPages>());
  const loader = useRef(load);
  latest.current = state;
  loader.current = load;
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    const previous = latest.current.key===key ? latest.current : snapshots.current.get(key) ?? latest.current;
    const sameKey = previous.key === key;
    const append = sameKey && previous.revision === revision;
    if (append && previous.value && !previous.error && (previous.done || previous.offset >= limit)) {
      if(latest.current!==previous)setState(previous);
      return;
    }
    const loadPage = loader.current;
    const controller = new AbortController();
    let offset = append ? previous.offset : 0;
    let items = append ? previous.value ?? [] : [];
    let done = false;
    setState({ key, revision, offset, value: sameKey ? previous.value : undefined, done: false, loading: true });
    const run = async () => {
      try {
        while (active && offset < limit && !done) {
          const page = await loadPage(offset, controller.signal);
          if (!active) return;
          const merged = new Map(items.map(item => [itemKey(item.kind, item.id, item.source), item]));
          for (const item of page) merged.set(itemKey(item.kind, item.id, item.source), item);
          items = [...merged.values()];
          offset += catalogPageSize;
          done = page.length < catalogPageSize;
        }
        if (active) {
          const next={key,revision,value:items,offset,done,loading:false};
          if(items.length<=500){
            snapshots.current.delete(key);snapshots.current.set(key,next);
            while(snapshots.current.size>6)snapshots.current.delete(snapshots.current.keys().next().value!);
          }
          setState(next);
        }
      } catch (error) {
        if (active) setState({ key, revision, value: append ? items : sameKey ? previous.value : undefined,
          offset: append ? offset : 0, done: false, loading: false, error: errorText(error) });
      }
    };
    const immediate = (append && previous.value) || cached(offset);
    // Cached pages can paint immediately. Coalesce uncached focus changes
    // within a frame instead of delaying every local SQLite read by 200 ms.
    let frame: number | undefined;
    if (immediate) void run();
    else frame = window.requestAnimationFrame(() => void run());
    return () => {
      active = false;
      if (frame !== undefined) window.cancelAnimationFrame(frame);
      controller.abort();
    };
  }, [key, revision, limit, enabled]);
  const snapshot=snapshots.current.get(key);
  return state.key===key ? state : snapshot?.revision===revision ? snapshot
    : {key,revision,offset:0,done:false,loading:true} as CatalogPages;
}

// Bound mounted rich rows independently of the number of cached or loaded items.
// Small lists keep their original structure and navigation.
function WindowedRows<T>({items,identify,render,pitch=72,initialId}: {
  items:T[]; identify:(item:T)=>string; render:(item:T)=>ReactNode; pitch?:number; initialId?:string;
}) {
  const host=useRef<HTMLDivElement>(null);
  const [top,setTop]=useState(0);
  const [height,setHeight]=useState(720);
  const pending=useRef<{id:string;control:number}|undefined>(undefined);
  const [focusId,setFocusId]=useState<string>();
  const virtual=items.length>120;
  const first=Math.max(0,Math.min(top,Math.max(0,items.length-1))-5);
  const last=Math.min(items.length,first+Math.min(48,Math.ceil(height/pitch)+12));
  const indices=Array.from({length:last-first},(_,i)=>first+i);
  const pinned=focusId===undefined?-1:items.findIndex(item=>identify(item)===focusId);
  if(virtual&&pinned>=0&&(pinned<first||pinned>=last))indices.push(pinned);
  indices.sort((a,b)=>a-b);
  function parent(){
    let node=host.current?.parentElement;
    while(node) {
      if(/(auto|scroll)/.test(getComputedStyle(node).overflowY)&&node.clientHeight>0)return node;
      node=node.parentElement;
    }
    return undefined;
  }
  function move(index:number) {
    const rect=host.current?.getBoundingClientRect();
    if(!rect)return;
    const scroll=parent();
    const delta=rect.top+index*pitch-(scroll?.getBoundingClientRect().top??0);
    if(scroll)scroll.scrollBy({top:delta,behavior:'instant'});else window.scrollBy({top:delta,behavior:'instant'});
    setTop(index);
  }
  useLayoutEffect(()=>{
    if(!virtual||!host.current)return;
    let frame=0;
    const measure=()=>{
      cancelAnimationFrame(frame);
      frame=requestAnimationFrame(()=>{
        if(!host.current)return;
        const scroll=parent();
        setHeight(scroll?.clientHeight??window.innerHeight);
        setTop(Math.max(0,Math.floor(((scroll?.getBoundingClientRect().top??0)-host.current.getBoundingClientRect().top)/pitch)));
      });
    };
    const observer=new ResizeObserver(measure);
    observer.observe(host.current);
    window.addEventListener('scroll',measure,true);window.addEventListener('resize',measure);
    measure();
    return()=>{observer.disconnect();cancelAnimationFrame(frame);window.removeEventListener('scroll',measure,true);window.removeEventListener('resize',measure);};
  },[virtual,pitch]);
  useLayoutEffect(()=>{
    if(!virtual||!initialId)return;
    const at=items.findIndex(item=>identify(item)===initialId);
    if(at>=0&&(at<first||at>=last))move(at);
  // Initial selected channel only; ordinary user scrolling must not snap back.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  },[virtual,initialId]);
  useLayoutEffect(()=>{
    if(!pending.current)return;
    const node=[...(host.current?.querySelectorAll<HTMLElement>('[data-window-id]')??[])].find(n=>n.dataset.windowId===pending.current?.id);
    const buttons=node?.querySelectorAll<HTMLElement>('button:not(:disabled):not([tabindex="-1"])');
    const target=buttons?.[Math.min(pending.current.control,buttons.length-1)];
    if(target){pending.current=undefined;focusForDirection(target);}
  });
  if(!virtual)return <>{items.map(render)}</>;
  return <div className="virtual-rich-rows" ref={host} style={{height:items.length*pitch}}
    onFocusCapture={e=>setFocusId((e.target as HTMLElement).closest<HTMLElement>('[data-window-id]')?.dataset.windowId)}
    onBlurCapture={e=>{if(!(e.relatedTarget instanceof Node)||!host.current?.contains(e.relatedTarget))setFocusId(undefined);}}
    onKeyDown={e=>{
      if(e.altKey||e.ctrlKey||e.metaKey||e.defaultPrevented)return;
      const cell=(e.target as HTMLElement).closest<HTMLElement>('[data-window-index]');
      if(!cell)return;
      const index=Number(cell.dataset.windowIndex);
      const next=e.key==='ArrowDown'?index+1:e.key==='ArrowUp'?index-1:e.key==='Home'?0:e.key==='End'?items.length-1:index;
      if(next===index||next<0||next>=items.length)return;
      e.preventDefault();
      const buttons=[...cell.querySelectorAll<HTMLElement>('button:not(:disabled):not([tabindex="-1"])')];
      const control=Math.max(0,buttons.indexOf(e.target as HTMLElement));
      pending.current={id:identify(items[next]),control};
      const node=[...(host.current?.querySelectorAll<HTMLElement>('[data-window-id]')??[])].find(n=>n.dataset.windowId===pending.current?.id);
      const candidates=node?.querySelectorAll<HTMLElement>('button:not(:disabled):not([tabindex="-1"])');
      const target=candidates?.[Math.min(control,candidates.length-1)];
      if(target){pending.current=undefined;focusForDirection(target);}
      else move(next);
    }}>
    {indices.map(i=>{const item=items[i];return <div className="virtual-rich-row" data-window-id={identify(item)} data-window-index={i}
      key={identify(item)} style={{top:i*pitch,height:pitch}}>{render(item)}</div>;})}
  </div>;
}

// The compact index owns logical order; only viewport cards are hydrated.
function VirtualCatalog({ index, titles, list, kind, api, category, sort, pinFavorites, revision, grantId, open, favorite, onHold, onInfo, retry, seed, remoteQuery, windowLoader, renderItem, initialOffset=0, scopeName, initialPage, onStaleWindow, onWindowItems, rowPitch=72 }: {
  index: CatalogIndex; titles: CatalogTitle[]; list: boolean; kind: ServerKind; api: ServerApi; category: string;
  sort: BrowseOrder; pinFavorites: boolean; revision: number; grantId: string; open: (item: ServerItem) => void;
  onHold?: (item: ServerItem) => void; onInfo?: (item: ServerItem) => void; favorite: (item: ServerItem) => void; retry: () => void; seed?: ServerItem[]; remoteQuery?:string;
  windowLoader?:(offset:number,token:string|undefined,signal:AbortSignal)=>Promise<CatalogWindow>;
  renderItem?:(item:ServerItem,index:number)=>ReactNode;initialOffset?:number;scopeName?:string;
  initialPage?: CatalogWindow; onStaleWindow?: () => void; onWindowItems?: (items: ServerItem[]) => void; rowPitch?:number;
}) {
  const isFavorite = useFavoriteState();
  const host = useRef<HTMLDivElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const [savedAnchor, setAnchor] = useViewState('catalog-anchor:' + JSON.stringify([scopeName??kind, category, sort, pinFavorites]), initialOffset);
  const [geometry, setGeometry] = useState({ columns: list ? 1 : 4, pitch: list ? rowPitch : 260, visible: 4 });
  const [startAnchor] = useState(initialPage ? initialOffset : savedAnchor);
  const anchor = initialPage ? startAnchor : savedAnchor;
  const [topRow, setTopRow] = useState(Math.floor(anchor / geometry.columns));
  const [cards, setCards] = useState(() => new Map((seed ?? []).map(item => [item.id, item])));
  const [failed, setFailed] = useState(false);
  const lastStale = useRef<string | undefined>(undefined);
  const pending = useRef<{ id?: string; at?:number; column: number } | undefined>(undefined);
  const focusAnchor = useRef<string | undefined>(undefined);
  const [retainedFocus,setRetainedFocus]=useState<string>();
  const initial = useRef(true);
  const remote=remoteQuery!==undefined||!!windowLoader;
  const loaderRef=useRef(windowLoader);loaderRef.current=windowLoader;
  const windowItemsRef=useRef(onWindowItems);windowItemsRef.current=onWindowItems;
  const staleWindowRef=useRef(onStaleWindow);staleWindowRef.current=onStaleWindow;
  const [windows,setWindows]=useState<{revision:number;token?:string;total?:number;pages:Map<number,ServerItem[]>}>(
    () => initialPage ? {revision, token:initialPage.revision, total:initialPage.total,
      pages:new Map([[initialPage.offset ?? 0,initialPage.items]])} : {revision,pages:new Map()});
  const scope = remote ? windows.token??'' : index.revision!;
  const windowsCurrent=windows.revision===revision;
  const [loadingCards, setLoadingCards] = useState(false);
  const length=remote?(windows.total??0):titles.length;
  const atItem=(at:number):ServerItem|undefined=>remote?windows.pages.get(Math.floor(at/100)*100)?.[at%100]:undefined;
  const atTitle=(at:number):CatalogTitle|undefined=>remote?atItem(at):titles[at];
  const titleKey=(at:number)=>remote?(atItem(at)?itemKey(atItem(at)!.kind, atItem(at)!.id, atItem(at)!.source):undefined):titles[at]?.id;
  const findTitle=(id:string)=>{
    if(!remote)return titles.findIndex(t=>t.id===id);
    for(const [offset,rows] of windows.pages){const at=rows.findIndex(t=>itemKey(t.kind, t.id, t.source)===id);if(at>=0)return offset+at;}
    return -1;
  };
  const totalRows = Math.ceil(length / geometry.columns);
  const firstRow = Math.max(0, Math.min(topRow, Math.max(0, totalRows - 1)) - 3);
  const endRow = Math.min(totalRows, firstRow + Math.max(1, Math.min(Math.floor(119/geometry.columns), geometry.visible + 7)));
  const first = firstRow * geometry.columns;
  const last = Math.min(length, endRow * geometry.columns);
  const positions=Array.from({length:last-first},(_,i)=>first+i);
  const pinned=retainedFocus===undefined?-1:findTitle(retainedFocus);
  if(pinned>=0&&(pinned<first||pinned>=last))positions.push(pinned);
  positions.sort((a,b)=>a-b);
  const ids = JSON.stringify(remote?[]:positions.map(i=>titles[i].id));
  const remotePages=JSON.stringify(remote?[...new Set([...(positions.length?positions:[Math.max(0,anchor)]).map(i=>Math.floor(i/100)*100)])]:[]);
  const windowRef=useRef(windows);windowRef.current=windows;
  // A navigation jump requests the target window directly. Retain at most six
  // rich pages; invalidated windows are replaced as a coherent snapshot.
  useEffect(()=>{
    if(!remote)return;
    const controller=new AbortController();let active=true;
    const old=windowRef.current;
    const offsets:number[]=JSON.parse(remotePages);
    const wanted=offsets.length?offsets:[0];
    const pages=old.revision===revision?new Map(old.pages):new Map<number,ServerItem[]>();
    let token=old.revision===revision?old.token:undefined;
    let total=old.total;
    if(token&&wanted.every(offset=>pages.has(offset))){setLoadingCards(false);return;}
    const load=(offset:number,token?:string)=>loaderRef.current
      ?loaderRef.current(offset,token,controller.signal):api.catalogWindow(kind,category,remoteQuery!,offset,sort,pinFavorites,token,controller.signal);
    const run=async()=>{
      try{
        setFailed(false);
        setLoadingCards(true);
        for(let attempt=0;attempt<2;attempt++){
          try{
            for(const offset of wanted){
              if(pages.has(offset)&&token)continue;
              const data=await load(offset,token);
              if(!active)return;
              token=data.revision;total=data.total;pages.set(offset,data.items);
            }
            break;
          }catch(error){
            if(!active)return;
            if(error instanceof ServerError && error.status===409 && staleWindowRef.current){
              staleWindowRef.current();
              return;
            }
            if(!(error instanceof ServerError)||error.status!==409||!token||attempt===1)throw error;
            pages.clear();token=undefined;
          }
        }
        for(const offset of [...pages.keys()]){
          if(!wanted.includes(offset)&&pages.size>6)pages.delete(offset);
        }
        if(active){setWindows({revision,token,total,pages});windowItemsRef.current?.([...pages.values()].flat());}
      }catch(error){if(active)setFailed(true);}
      finally { if (active) setLoadingCards(false); }
    };
    void run();
    return()=>{active=false;controller.abort();};
  },[remote,remoteQuery,api,kind,category,sort,pinFavorites,revision,remotePages,scopeName]);
  const lookup = useRef(cards);
  lookup.current = cards;
  const lastScope = useRef(scope);
  const lastRevision = useRef(revision);
  function scrollParent() {
    let node = host.current?.parentElement;
    while (node) {
      if (/(auto|scroll)/.test(getComputedStyle(node).overflowY) && node.clientHeight > 0) return node;
      node = node.parentElement;
    }
    return undefined;
  }
  function scrollToRow(row: number) {
    const rect = host.current?.getBoundingClientRect();
    if (!rect) return;
    const parent = scrollParent();
    const delta = rect.top + row * geometry.pitch - (parent?.getBoundingClientRect().top ?? 0);
    if (parent) parent.scrollBy({ top: delta, behavior: 'instant' });
    else window.scrollBy({ top: delta, behavior: 'instant' });
    setTopRow(row);
  }
  useLayoutEffect(() => {
    const element = grid.current;
    if (!element || !host.current) return;
    let frame = 0;
    const measure = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const node = grid.current;
        const outer = host.current;
        if (!node || !outer) return;
        const style = getComputedStyle(node);
        const columns = list ? 1 : Math.max(1, style.gridTemplateColumns.split(' ').filter(v => v.endsWith('px')).length);
        const gap = list ? 0 : parseFloat(style.rowGap) || 0;
        const width = list ? node.clientWidth : (node.clientWidth - (parseFloat(style.paddingRight)||0) -
          (columns-1)*(parseFloat(style.columnGap)||0))/columns;
        const pitch = list ? rowPitch : Math.max(100, width * 260 / 202 + 60 + gap);
        const parent = scrollParent();
        const rect = outer.getBoundingClientRect();
        const height = parent?.clientHeight ?? window.innerHeight;
        const row = Math.max(0, Math.floor(((parent?.getBoundingClientRect().top ?? 0)-rect.top)/pitch));
        setGeometry(old => old.columns === columns && Math.abs(old.pitch-pitch)<.5 && old.visible === Math.ceil(height/pitch)
          ? old : {columns, pitch, visible:Math.ceil(height/pitch)});
        if (!initial.current) setTopRow(row);
      });
    };
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    window.addEventListener('scroll', measure, true);
    window.addEventListener('resize', measure);
    measure();
    return () => { observer.disconnect(); cancelAnimationFrame(frame); window.removeEventListener('scroll', measure, true); window.removeEventListener('resize', measure); };
  }, [list,rowPitch]);
  useLayoutEffect(() => {
    if (!initial.current) return;
    initial.current = false;
    if(remote&&windows.total===undefined){initial.current=true;return;}
    if (initialPage || anchor > 0) scrollToRow(Math.floor(Math.min(anchor, Math.max(0,length-1))/geometry.columns));
  }, [geometry, length,windows.total,remote]);
  useLayoutEffect(() => {
    // Preserve a focused title when membership is reconciled or order changes.
    if (lastScope.current === scope) return;
    lastScope.current = scope;
    if(pending.current)return;
    const id = focusAnchor.current;
    if (!id) return;
    const at = findTitle(id);
    if (at < 0) {
      if(remote&&length>0&&host.current?.contains(document.activeElement)){
        const next=Math.min(anchor,length-1);pending.current={at:next,column:0};scrollToRow(Math.floor(next/geometry.columns));
      }
      return;
    }
    if (host.current?.contains(document.activeElement) || document.activeElement === document.body) {
      pending.current = {id, column:0};
      scrollToRow(Math.floor(at/geometry.columns));
    }
  }, [scope, titles, geometry.columns,windows]);
  useLayoutEffect(() => {
    if (!pending.current) return;
    const target = [...(grid.current?.querySelectorAll<HTMLElement>('[data-catalog-id]') ?? [])]
      .find(cell => pending.current?.id!==undefined?cell.dataset.catalogId===pending.current.id:
        Number(cell.dataset.catalogIndex)===pending.current?.at&&!!cell.dataset.catalogId);
    const buttons = target?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)');
    const button = buttons?.[Math.min(pending.current.column, buttons.length-1)];
    if (button) {
      pending.current = undefined;
      if(renderItem)focusForDirection(button);else button.focus({preventScroll:true});
      button.scrollIntoView({block:'nearest',inline:'nearest',behavior:'instant'});
    }
  });
  useEffect(() => {
    if(remote)return;
    const controller = new AbortController();
    const changed = lastRevision.current !== revision;
    // Mark the revision only after successful hydration, so an aborted
    // update cannot leave stale visible badges indefinitely.
    // Never reuse hydrated rows across authorization/revision invalidation.
    const base = changed ? new Map<string, ServerItem>() : new Map(lookup.current);
    const wanted: string[] = JSON.parse(ids);
    const missing = wanted.filter(id => changed || !base.has(id));
    // Authorization transitions remount this component via indexKey.
    // Ordinary watch/catalog updates keep the visible controls mounted.
    setLoadingCards(missing.length > 0);
    if (!missing.length) return;
    let active = true;
    setFailed(false);
    void api.catalogItems(kind,category,sort,pinFavorites,scope,missing,controller.signal).then(result => {
      if (!active) return;
      lastRevision.current = revision;
      for (const item of result.items) { base.delete(item.id); base.set(item.id,item); }
      while (base.size > 400) base.delete(base.keys().next().value!);
      setCards(base);
    }, error => {
      if (!active) return;
      setFailed(true);
      if (error instanceof ServerError && error.status === 409 && lastStale.current !== scope) { lastStale.current = scope; retry(); }
    }).finally(() => { if (active) setLoadingCards(false); });
    return () => { active=false; controller.abort(); };
  }, [api, kind, category, sort, pinFavorites, scope, revision, ids,remote]);
  return <>
    {loadingCards && <RefreshIndicator />}
    {remote&&windows.total===0&&windowsCurrent&&!failed&&<Empty>No matching cached titles</Empty>}
    <div ref={host} className="catalog-virtual" style={{height:totalRows * geometry.pitch}}>
    <div ref={grid} className={list ? 'catalog-virtual-list' : 'poster-grid catalog-virtual-grid'}
      style={{top:0,height:totalRows*geometry.pitch,display:'grid',...(list?{gridTemplateColumns:'minmax(0,1fr)'}:{})}}
      onFocusCapture={event => {
        const cell=(event.target as HTMLElement).closest<HTMLElement>('[data-catalog-index]');
        if (cell) { focusAnchor.current=cell.dataset.catalogId; setRetainedFocus(cell.dataset.catalogId); setAnchor(Number(cell.dataset.catalogIndex)); }
      }}
      onBlurCapture={event=>{if(!(event.relatedTarget instanceof Node)||!grid.current?.contains(event.relatedTarget)){pending.current=undefined;setRetainedFocus(undefined);}}}
      onPointerDownCapture={()=>{pending.current=undefined;}}
      onKeyDown={event => {
        if (event.altKey || event.ctrlKey || event.metaKey) return;
        const cell=(event.target as HTMLElement).closest<HTMLElement>('[data-catalog-index]');
        if (!cell) return;
        const at=pending.current?.at??Number(cell.dataset.catalogIndex);
        let next=at;
        if(event.key==='ArrowUp') next=at-geometry.columns;
        else if(event.key==='ArrowDown') next=at+geometry.columns;
        else if(event.key==='Home') next=0;
        else if(event.key==='End') next=length-1;
        else if(!list && event.key==='ArrowLeft' && at%geometry.columns>0) next=at-1;
        else if(!list && event.key==='ArrowRight' && at%geometry.columns<geometry.columns-1) next=at+1;
        else return;
        if(next>=length && event.key==='ArrowDown' && Math.floor(at/geometry.columns)<totalRows-1) next=length-1;
        if(next<0 || next>=length || next===at) return;
        event.preventDefault();
        const target=titleKey(next);
        const column=Math.max(0,[...cell.querySelectorAll('button:not(:disabled)')].indexOf(event.target as HTMLButtonElement));
        pending.current={id:target,at:next,column};
        if(next<first || next>=last || !target) scrollToRow(Math.floor(next/geometry.columns));
        else {
          const node=[...(grid.current?.querySelectorAll<HTMLElement>('[data-catalog-id]')??[])].find(el=>el.dataset.catalogId===target);
          const buttons=node?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)');
          const button=buttons?.[Math.min(column,buttons.length-1)];
          if(button){pending.current=undefined;if(renderItem)focusForDirection(button);else button.focus({preventScroll:true});button.scrollIntoView({block:'nearest',behavior:'instant'});}
        }
      }}>
      {positions.map(i => {
        const title=atTitle(i);
        if(!title)return <div key={'pending-'+i} aria-hidden="true" className="catalog-cell catalog-placeholder"
          style={{position:'absolute',top:Math.floor(i/geometry.columns)*geometry.pitch,gridColumnStart:i%geometry.columns+1,gridColumnEnd:i%geometry.columns+2,left:0,right:0,height:list?rowPitch:geometry.pitch}}/>;
        const hydrated=remote?atItem(i):cards.get(title.id);
        const item:ServerItem=hydrated ? {...hydrated,title:title.title} : {id:title.id,title:title.title,kind,parent:null,added:null,favorite:false,watched:false,position:0};
        return <div key={titleKey(i)} data-catalog-index={i} data-catalog-id={titleKey(i)} className="catalog-cell"
          style={{position:'absolute',top:Math.floor(i/geometry.columns)*geometry.pitch,gridColumnStart:i%geometry.columns+1,gridColumnEnd:i%geometry.columns+2,left:0,right:0,height:list ? rowPitch : geometry.pitch-(parseFloat(grid.current ? getComputedStyle(grid.current).rowGap : '29')||0)}}>
          {renderItem?renderItem(item,i):list ? <Row title={item.title} detail={media(item,grantId).meta} focusId={itemKey(kind,item.id,item.source)}
            leading={<RowArtwork src={artwork(grantId,item)} kind={kind}/>} open={()=>open(item)} remoteInfo={onInfo && (()=>onInfo(item))} onHold={onHold && (()=>onHold(item))}
            trailing={hydrated && <Favorite title={item.title} active={isFavorite(item)} action={()=>favorite(item)}/>}/>
          : <ItemCard item={item} grantId={grantId} caption={kind==='series' ? (item.seasons ? item.seasons+' '+(item.seasons===1?'Season':'Seasons') : '') : null}
              progress={kind==='movie'&&!item.watched ? item.progress ?? undefined : undefined}
              open={()=>open(item)} remoteInfo={onInfo && (()=>onInfo(item))} onHold={onHold && (()=>onHold(item))} favorite={hydrated ? ()=>favorite(item) : undefined}/>}
        </div>;
      })}
    </div>
    {failed && <button className="catalog-window-retry" onClick={retry}>Retry card details</button>}
  </div></>;
}

// Keep category navigation history scoped to the server/profile browse preference key.
const lastLiveChannels = new Map<string, { id: string; limit: number; index?:number }>();
function ServerBrowse({ api, grantId, revisions, retry, refreshTopic, open, favorite, playback, kind, prefKey, selected, initialCategory = '', deferPreview = false, back, notice, play, openDownloads, openCatchup }: Actions & {
  kind: ServerKind; prefKey: string; selected?: ServerItem; initialCategory?: string; deferPreview?: boolean; openCatchup: (channel: ServerItem) => void;
}) {
  const isMobile = useIsMobile();
  const isFavorite = useFavoriteState();
  const [category, setCategory] = useViewState('server-category', initialCategory);
  const [text, setText] = useViewState('server-filter', '');
  const [searchOpen, setSearchOpen] = useState(false);
  const searchButtonRef = useRef<HTMLButtonElement>(null);
  const memoryKey = (id: string) => JSON.stringify([prefKey, id]);
  const [limit, setLimit] = useViewState('server-limit', kind === 'live' ? lastLiveChannels.get(memoryKey(category))?.limit ?? 100 : 100);
  const [refreshing, setRefreshing] = useState(false);
  const [editing, setEditing] = useState(false);
  const [{ sort: selectedSort, fallback, pinFavorites, list }, updatePrefs] = useBrowsePreferences(prefKey, kind);
  const sort: BrowseOrder = selectedSort === 'recent' ? `recent_${fallback}` : selectedSort;
  const [focused, setFocused] = useState<ServerItem>();
  const [preview, setPreview] = useState(selected);
  const [previewEnabled,setPreviewEnabled]=useState(!deferPreview || !!selected);
  useEffect(()=>{
    if(previewEnabled)return;
    const enter=(event:Event)=>{if(event.target instanceof HTMLElement && event.target.closest('main [data-browse-pane], main [data-browse-toolbar]'))setPreviewEnabled(true);};
    document.addEventListener('focusin',enter);document.addEventListener('pointerdown',enter);
    return()=>{document.removeEventListener('focusin',enter);document.removeEventListener('pointerdown',enter);};
  },[previewEnabled]);
  const [heldItem, setHeldItem] = useState<ServerItem>();
  const [infoItem, setInfoItem] = useState<ServerItem>();
  useBackLayer(!!infoItem, () => setInfoItem(undefined));
  const [full, setFull] = useState(!!selected);
  const opener = useRef<HTMLElement | null>(null);
  const holdTimer = useRef<number | undefined>(undefined);
  const heldClick = useRef(false);
  const cycleFocus = useRef<-1 | 1 | undefined>(undefined);
  const cycling = useRef(false);
  useBackLayer(!!heldItem, () => setHeldItem(undefined));
  const restoring = useRef(false);
  useEffect(() => {
    if (!focused || full || editing || heldItem) return;
    const timer = window.setTimeout(() => setPreview(focused), 350);
    return () => window.clearTimeout(timer);
  }, [focused, full, editing, heldItem]);
  function enterFullscreen(item: ServerItem, button?: HTMLElement | null) {
    if (button) opener.current = button;
    lastLiveChannels.set(memoryKey(category), { ...lastLiveChannels.get(memoryKey(category)), id: item.id, limit });
    setFocused(undefined);
    setPreview(item);
    setFull(true);
  }
  function exitFullscreen() {
    restoring.current = true;
    setFull(false);
  }
  useLayoutEffect(() => {
    if (full || !restoring.current) return;
    restoring.current = false;
    if (opener.current?.closest('.channel-row')) {
      const selectedRow = document.querySelector<HTMLElement>('.channel-row.selected > button');
      if (selectedRow) { selectedRow.focus({ preventScroll: true }); return; }
    }
    if (opener.current?.isConnected) opener.current.focus({ preventScroll: true });
    else if (live && document.querySelector<HTMLElement>('.live-title [aria-label="Play channel"]'))
      document.querySelector<HTMLElement>('.live-title [aria-label="Play channel"]')?.focus({ preventScroll: true });
    else restoreFocus();
  }, [full]);
  const catalogRevision = (kind === 'live' ? revisions.liveCatalog : kind === 'movie' ? revisions.movieCatalog : revisions.seriesCatalog)
    + (revisions.catalogScopes[kind]??0)
    + (revisions.catalogScopes[kind+':'+(category && category!=='favorites'?encodeURIComponent(category):'*')]??0);
  const capabilities = useLoad('browse-capabilities', revisions.catalog, () => api.capabilities());
  const libraries=useLoad('browse-local-'+kind,revisions.catalog,()=>api.localLibraryRoots(),kind!=='live'&&capabilities.value?.local_library===true);
  const local=kind!=='live'&&category.startsWith('local:');
  const mixed=category===''&&libraries.value?.items.some(r=>r.kind===kind)===true;
  const localRoot=libraries.value?.items.find(r=>'local:'+r.id===category);
  const indexKey=JSON.stringify([prefKey,kind,mixed,category,sort,pinFavorites,revisions.parental,revisions.portals]);
  const index = useLoad(indexKey,catalogRevision,signal=>api.catalogIndex(kind,category,sort,pinFavorites,signal),
    !mixed&&!local&&capabilities.value?.catalog_index===true && kind!=='live' && category!=='favorites');
  const compact=!mixed&&!local&&kind!=='live' && category!=='favorites' && capabilities.value?.catalog_index===true && index.value?.bounded===true && !!index.value.revision;
  const coverage=useLoad('coverage:'+indexKey,catalogRevision,signal=>api.catalogStatus(kind,category,signal),
    !local&&capabilities.value?.catalog_status===true&&category!=='favorites');
  const [coldStatus,setColdStatus]=useState<CatalogJobStatus>();
  const [manualJob,setManualJob]=useState<{id:string;category:string}>();
  const complete=coverage.value?.complete??index.value?.complete;
  const coldDemand=capabilities.value?.scoped_catalog_sync===true && category!=='' && category!=='favorites' && complete===false;
  useEffect(()=>{
    setColdStatus(undefined);
    if(!coldDemand)return;
    let active=true;
    let handle:string|undefined;
    let timer:number|undefined;
    const controller=new AbortController();
    const poll=async()=>{
      if(!active||!handle)return;
      try {
        const status=await api.catalogJob(handle,controller.signal);
        if(!active)return;
        setColdStatus(status);
        if(status.state==='queued'||status.state==='running')timer=window.setTimeout(()=>void poll(),2000);
        else if(status.state==='completed')refreshTopic('catalog',undefined,{kind,category});
      }catch(e){if(active)setColdStatus({state:'failed',error:errorText(e)});}
    };
    timer=window.setTimeout(()=>{
      void api.syncCatalogScope(kind,category,'browse').then(job=>{
        handle=job.id;
        if(!active){void api.withdrawCatalogJob(handle).catch(()=>{});return;}
        setColdStatus(job.status);
        void poll();
      },e=>{if(active)setColdStatus({state:'failed',error:errorText(e)});});
    },250);
    return ()=>{
      active=false;controller.abort();window.clearTimeout(timer);
      if(handle)void api.withdrawCatalogJob(handle).catch(()=>{});
    };
  },[api,kind,category,coldDemand,indexKey]);
  useEffect(()=>{
    if(!manualJob)return;
    let active=true;
    let timer:number|undefined;
    const controller=new AbortController();
    const poll=async()=>{
      try {
        const status=await api.catalogJob(manualJob.id,controller.signal);
        if(!active)return;
        if(status.state==='queued'||status.state==='running'){
          timer=window.setTimeout(()=>void poll(),2000);
          return;
        }
        setRefreshing(false);setManualJob(undefined);
        if(status.state==='completed'){refreshTopic('catalog',undefined,{kind,category:manualJob.category||undefined});notice('');}
        else if(status.state==='failed')notice(status.error??'Catalog refresh failed');
      }catch(e){if(active){setRefreshing(false);setManualJob(undefined);notice(errorText(e));}}
    };
    void poll();
    return ()=>{active=false;controller.abort();window.clearTimeout(timer);};
  },[api,manualJob]);
  const compactTitles=useMemo(()=> {
    const needle=text.trim().toLowerCase();
    const rows=index.value?.items??[];
    return needle ? rows.filter(row=>row.title.toLowerCase().includes(needle)):rows;
  },[index.value,text]);
  const [fallbackQuery,setFallbackQuery]=useState('');
  useEffect(()=>{
    if(compact || category==='favorites'&&capabilities.value?.result_windows!==true) {setFallbackQuery('');return;}
    const timer=window.setTimeout(()=>setFallbackQuery(text.trim()),250);
    return ()=>window.clearTimeout(timer);
  },[text,category,compact,capabilities.value?.result_windows]);
  const categories = useLoad('categories-' + kind, revisions.catalog, () => api.categories(kind));
  const editorCategories={...categories,value:[...(libraries.value?.items??[]).filter(r=>r.kind===kind).map(r=>({id:'local:'+r.id,name:r.label+' · Local',hidden:!!r.hidden})),...categories.value??[]]};
  const counts = useLoad('counts-' + kind, revisions.counts, () => api.catalogCounts(kind));
  const query=category==='favorites'&&capabilities.value?.result_windows!==true?'':fallbackQuery;
  const count = local?localRoot?.count:counts.value && (category === 'favorites' ? counts.value.favorites : category ? counts.value.categories[category] ?? 0 : counts.value.all);
  const largeLive=kind==='live'&&(count??0)>100&&(category==='favorites'?capabilities.value?.result_windows===true:capabilities.value?.catalog_window===true);
  const oversized = !mixed&&!local&&!compact && index.value?.bounded === false && kind !== 'live' && category !== 'favorites';
  const favoriteWindow=(kind!=='live'||largeLive)&&category==='favorites'&&capabilities.value?.result_windows===true;
  const remoteWindow=oversized&&capabilities.value?.catalog_window===true||favoriteWindow||largeLive;
  const pageKey = JSON.stringify([indexKey, query]);
  const [pageCursor,setPageCursor] = useState({key:'',offset:0});
  const pageOffset = pageCursor.key === pageKey ? pageCursor.offset : 0;
  const pageResult = useLoad(pageKey+':'+pageOffset,catalogRevision,
    signal=>api.catalog(kind,pageOffset,category || undefined,query,catalogPageSize,sort,pinFavorites,signal),oversized&&!remoteWindow);
  const pages = useCatalogPages(JSON.stringify([kind, category, mixed,sort, pinFavorites,query,revisions.parental,revisions.portals]), catalogRevision, limit,
    offset => !query && api.hasBrowsePage(kind, category, sort, pinFavorites, offset, catalogPageSize),
    async (offset, signal) => local||mixed?(await api.localCatalog(kind==='movie'?'movie':'series',local?category.slice(6):undefined,query,offset,catalogPageSize,sort,pinFavorites)).items: category === 'favorites' ? api.favorites(kind, offset, false, sort, signal)
      : (await api.catalog(kind, offset, category || undefined, query, catalogPageSize, sort, pinFavorites, signal)).items,!compact&&!oversized&&!remoteWindow);
  const result: CatalogPages = oversized ? {key:pageKey,revision:catalogRevision,offset:pageOffset+(pageResult.value?.items.length??0),done:(pageResult.value?.items.length??0)<catalogPageSize,loading:pageResult.loading,error:pageResult.error,value:pageResult.value?.items} : pages;
  const [liveWindow,setLiveWindow]=useState<{key:string;items:ServerItem[]}>();
  const title = names[kind];
  const items = useMemo(() => {
    const needle = text.trim().toLowerCase();
    const list = largeLive ? (liveWindow?.key===pageKey?liveWindow.items:[]) : result.value ?? [];
    return needle ? list.filter(item => item.title.toLowerCase().includes(needle)) : list;
  }, [result.value, text,largeLive,liveWindow,pageKey]);
  const remembered = lastLiveChannels.get(memoryKey(category));
  const fallbackChannel = items.find(item => item.id === remembered?.id) ?? items[0];
  const currentPreview = preview && items.find(item => item.id === preview.id);
  const channel = full || largeLive ? currentPreview ?? preview ?? fallbackChannel : currentPreview ?? fallbackChannel;
  const selectedChannelId = focused && (largeLive || items.some(item => item.id === focused.id)) ? focused.id : channel?.id;
  function selectChannel(item: ServerItem,index?:number) {
    // Highlight now; debounce only the actual stream/EPG switch.
    setPreview(old => old ?? channel);
    lastLiveChannels.set(memoryKey(category), { id: item.id, limit,index });
    setFocused(item);
  }
  useLayoutEffect(() => {
    if (!full || !cycleFocus.current) return;
    document.querySelector<HTMLElement>(`[data-focus-id="cycle-channel:${cycleFocus.current}"]`)?.focus({ preventScroll: true });
    cycleFocus.current = undefined;
  }, [channel?.id, full]);
  async function cycle(direction: -1 | 1, preserveButton = false) {
    if (!channel || cycling.current) return;
    const index = items.findIndex(item => item.id === channel.id);
    let next = !largeLive && index >= 0 ? items[index + direction] : undefined;
    if (!next) {
      cycling.current = true;
      try {
        next = await api.adjacentLiveChannel(channel.id, category, sort, pinFavorites, text.trim(), direction < 0) ?? undefined;
      } catch (e) {
        notice(errorText(e));
      } finally {
        cycling.current = false;
      }
    }
    if (!next || next.id === channel.id) return;
    cycleFocus.current = preserveButton ? direction : undefined;
    setFocused(undefined);
    lastLiveChannels.set(memoryKey(category), { id: next.id, limit });
    setPreview(next);
  }
  const slowRefresh = useSlowOperation(refreshing);
  async function refresh() {
    if (refreshing) return;
    setRefreshing(true);
    if(category!=='favorites'&&capabilities.value?.scoped_catalog_sync===true){
      try {
        const job=await api.syncCatalogScope(kind,category,'refresh');
        setManualJob({id:job.id,category});
      }catch(e){setRefreshing(false);notice(errorText(e));}
      return;
    }
    try { if (category === 'favorites') await api.favorites(kind, 0, true, sort); else await api.refresh(kind, category || undefined); retry(); notice(''); }
    catch (e) { notice(errorText(e)); }
    finally { setRefreshing(false); }
  }
  const live = kind === 'live';
  const visibleCategories = useMemo(() => categories.value?.filter(row => !row.hidden), [categories.value]);
  const selectedCategory = visibleCategories?.find(value => value.id === category);
  const allLabel = live ? 'All Channels' : 'All ' + title;
  const categoryLabel = localRoot?.label??(category === 'favorites' ? 'Favourites' : selectedCategory?.name ?? (live ? allLabel : title));
  const more = !compact && !oversized && !remoteWindow && !result.done && !result.error && !!result.value && (count === undefined || count > result.offset);
  const change = (id: string) => { if (id === category) return; if (kind === 'live' && selectedChannelId) lastLiveChannels.set(memoryKey(category), { ...lastLiveChannels.get(memoryKey(category)), id: selectedChannelId, limit }); setCategory(id); setLimit(kind === 'live' ? lastLiveChannels.get(memoryKey(id))?.limit ?? 100 : 100); setText(''); setSearchOpen(false); setFallbackQuery(''); setFocused(undefined); setPreview(undefined); setManualJob(undefined); setRefreshing(false); };
  const filterLabel = live ? 'Filter channels...' : kind === 'series' ? 'Filter TV shows...' : 'Filter movies...';
  const searchLabel = filterLabel.replace(/…|\.\.\./g, '');
  const searchVisible = searchOpen || text.length > 0;
  const closeSearch = () => {
    setText('');
    if (live) { setFocused(undefined); setPreview(undefined); }
    setSearchOpen(false);
    requestAnimationFrame(() => searchButtonRef.current?.focus());
  };
  const renderChannel=(item:ServerItem,index?:number)=>{
          const number = item.channel_number == null ? undefined : String(item.channel_number).padStart(3, '0');
          const selected = selectedChannelId === item.id;
          const mark = item.title.trim().split(/\s+/u).slice(0, 3).map(word => Array.from(word)[0]).join('').toUpperCase();
          return <div key={item.id} data-tv-color-scope className={`channel-row${selected ? ' selected' : ''}`}>
          <button aria-label={item.title} aria-description={number && `Channel ${number}`} aria-current={selected || undefined}
              onPointerDown={() => { heldClick.current = false; window.clearTimeout(holdTimer.current); holdTimer.current = window.setTimeout(() => { heldClick.current = true; setHeldItem(item); }, HOLD_DURATION_MS); }}
              onPointerUp={() => window.clearTimeout(holdTimer.current)} onPointerLeave={() => window.clearTimeout(holdTimer.current)}
              onContextMenu={event => { event.preventDefault(); heldClick.current = true; setHeldItem(item); }}
              data-focus-id={'live:' + item.id} data-navigation="preview-on-focus"
              onFocus={() => { if (isDirectionalSelection()) selectChannel(item,index); }}
              onBlur={() => { window.clearTimeout(holdTimer.current); holdTimer.current = undefined; }}
              onKeyDown={event => {
                if (event.key !== 'Enter') return;
                event.preventDefault();
                if (event.repeat) return;
                heldClick.current = false;
                window.clearTimeout(holdTimer.current);
                holdTimer.current = window.setTimeout(() => { holdTimer.current = undefined; heldClick.current = true; setHeldItem(item); }, HOLD_DURATION_MS);
              }}
              onKeyUp={event => {
                if (event.key !== 'Enter' || holdTimer.current === undefined) return;
                event.preventDefault(); window.clearTimeout(holdTimer.current); holdTimer.current = undefined;
                enterFullscreen(item, event.currentTarget);
              }} onClick={() => { if (heldClick.current) { heldClick.current = false; return; } selectChannel(item,index); setPreview(item); }}>
              <small className="channel-number" aria-hidden="true">{number ?? '—'}</small>
              <b className="channel-mark" aria-hidden="true"><Thumbnail src={artwork(grantId, item)} fallback={logoArtwork(item)} /><span>{mark}</span></b>
              <span>{item.title}{item.catchup && <small className="accent">⌁ Catch-up</small>}</span>
            </button>
            <Favorite title={item.title} active={isFavorite(item)} action={() => favorite(item)} />
          </div>;
        };
  return <><Heading title={title} browseToolbar>
    <div className="browse-actions" role="group" aria-label="Browse actions">
    {!local&&<IconButton label={refreshing ? 'Refreshing…' : category === 'favorites' ? 'Refresh favourites' : category ? 'Refresh category' : 'Refresh categories'} aria-busy={refreshing} aria-disabled={refreshing} data-focus-id="browse-refresh" onClick={() => void refresh()}><RefreshCw /></IconButton>}
    <IconButton label="List view" aria-pressed={list} onClick={() => updatePrefs({ list: true })}><List /></IconButton>
    <IconButton label="Grid view" aria-pressed={!list} onClick={() => updatePrefs({ list: false })}><Grid2X2 /></IconButton>
    <BrowseOrderControls kind={kind} sort={selectedSort} pinFavorites={pinFavorites} favoritesOnly={category === 'favorites'} iconOnly
      changeSort={sort => { updatePrefs({ sort }); setLimit(100); }}
      changePin={pinFavorites => { updatePrefs({ pinFavorites }); setLimit(100); }} />
    {(isMobile || !searchVisible) && <IconButton ref={searchButtonRef}
      label={searchVisible ? 'Hide search' : searchLabel} aria-expanded={searchVisible} aria-pressed={searchVisible}
      onClick={() => { if (searchVisible) closeSearch(); else setSearchOpen(true); }}><Search /></IconButton>}</div>
    {searchVisible && <Filter label={filterLabel} value={text} autoFocus={searchOpen} onClose={closeSearch}
      change={value => { setText(value); if (live) { setFocused(undefined); setPreview(undefined); } }} />}</Heading>
    {refreshing && <RefreshIndicator label={slowRefresh ? 'Still refreshing from the portal' : 'Refreshing from the portal'} />}
    <div className={live ? 'live-layout' : 'browse-layout'}>
      <aside className="panel categories" data-browse-pane="categories">
        <header><h3>Categories{visibleCategories && ` (${visibleCategories.length})`}</h3>
          <IconButton data-list-config label="Edit categories" onClick={() => setEditing(true)}><Settings /></IconButton></header>
        <Button selectOnFocus primary={!category} aria-label={allLabel} aria-pressed={!category} onClick={() => change('')}><ListVideo size={16} />{allLabel}
          {counts.value && <small>{counts.value.all.toLocaleString()}</small>}</Button>
        <Button selectOnFocus primary={category === 'favorites'} aria-label="Favourites" aria-pressed={category === 'favorites'} onClick={() => change('favorites')}>
          <Heart size={14} />Favourites{counts.value && <small>{counts.value.favorites.toLocaleString()}</small>}</Button>
        {libraries.value?.items.filter(r=>!r.hidden&&r.kind===kind).map(r=><Button selectOnFocus key={'local:'+r.id} primary={category==='local:'+r.id} onClick={()=>change('local:'+r.id)}><span>{r.label}</span><small>Local · {r.count}</small></Button>)}
        <Status result={categories} retry={retry} />
        {counts.error && <Status result={counts} retry={retry} />}
        {visibleCategories?.map(row => <Button selectOnFocus key={row.id} data-focus-id={'category:' + row.id} primary={row.id === category} aria-label={row.name}
          aria-pressed={row.id === category} onClick={() => change(row.id)}>
          <span>{row.name}</span>{counts.value && <small>{(counts.value.categories[row.id] ?? 0).toLocaleString()}</small>}
        </Button>)}
      </aside>
      <section data-browse-pane={live ? 'channels' : 'results'} className={live ? `panel channel-list${list ? ' compact-channels' : ''}` : ''}>
        <h3>{categoryLabel}{count !== undefined && ` (${count.toLocaleString()})`}</h3>
        {!compact&&!remoteWindow && <Status result={result} retry={retry} overlay />}
        {complete===false && <p role="status" className="muted">Catalog incomplete · {coldStatus?.available??coverage.value?.available??index.value?.available??0} cached titles
          {coldStatus?.reported_rows!=null&&coldStatus?.observed_rows!=null?` · Scanned ${coldStatus.observed_rows} of ${coldStatus.reported_rows} portal rows`:''}
          {coldStatus?.state==='running'?' · Loading more from portal…':coldStatus?.state==='queued'?' · Refresh queued':''}</p>}
        {(coldStatus?.state==='failed'||coverage.value?.state==='failed') && <p role="status" className="muted">{coldStatus?.error??coverage.value?.error??'Catalog refresh failed'} <Button onClick={()=>void refresh()}>Retry category</Button></p>}
        {compact && index.error && <p role="status" className="muted">Showing cached titles. <Button onClick={retry}>Retry</Button></p>}
        {compact && !compactTitles.length && <Empty>{index.value?.complete ? 'No matching titles' : 'No matching cached titles yet'}</Empty>}
        {!compact&&!remoteWindow && !items.length && !result.loading && !result.error && <Empty>{text ? 'No matching cached titles' : category === 'favorites' ? 'No favourites found' : 'Empty catalog. Refresh categories, select one, then refresh that category.'}</Empty>}
        {compact ? <VirtualCatalog key={indexKey+':'+list} index={index.value!} titles={compactTitles} list={list} kind={kind}
          api={api} category={category} sort={sort} pinFavorites={pinFavorites} revision={catalogRevision} grantId={grantId}
          seed={result.value} open={open} favorite={favorite} onHold={setHeldItem} onInfo={setInfoItem} retry={retry}/>
        : remoteWindow ? <VirtualCatalog key={pageKey+':'+list} index={index.value??{bounded:false,complete:true,items:[]}} titles={[]} list={largeLive||list} kind={kind}
          api={api} category={category} sort={sort} pinFavorites={pinFavorites} revision={catalogRevision} grantId={grantId}
          remoteQuery={query} initialOffset={largeLive&&!query?remembered?.index??0:0} rowPitch={largeLive&&list?56:72} renderItem={largeLive?renderChannel:undefined} onWindowItems={largeLive?items=>setLiveWindow({key:pageKey,items}):undefined} windowLoader={favoriteWindow?(offset,token,signal)=>api.resultWindow('favorites',kind,query,offset,sort,token,signal):undefined}
          open={open} favorite={favorite} onHold={setHeldItem} onInfo={setInfoItem} retry={retry}/>
        : live ? <WindowedRows items={items} identify={item=>item.id} pitch={list?56:72} initialId={selectedChannelId ?? remembered?.id ?? selected?.id} render={renderChannel} /> : list ? <WindowedRows items={items} identify={item=>itemKey(item.kind, item.id, item.source)} render={item => <Row key={itemKey(item.kind, item.id, item.source)} title={item.title} detail={media(item, grantId).meta}
          leading={<RowArtwork src={artwork(grantId, item)} kind={item.kind} />}
          open={() => open(item)} remoteInfo={() => item.source==='local'?open(item):setInfoItem(item)} onHold={() => item.source==='local'?open(item):setHeldItem(item)} trailing={<Favorite title={item.title} active={isFavorite(item)} action={() => favorite(item)} />} />} />
          : <div className="poster-grid">{items.map(item => {
            const movieProgress = kind === 'movie' && !item.watched && item.progress != null && item.progress > 0 && item.progress < 1 ? item.progress : undefined;
            const seriesCaption = kind === 'series'
              ? (item.seasons ? `${item.seasons} ${item.seasons === 1 ? 'Season' : 'Seasons'}` : '')
              : null;
            return <ItemCard key={itemKey(item.kind, item.id, item.source)} item={item} grantId={grantId}
              caption={seriesCaption} progress={movieProgress}
              open={() => open(item)} remoteInfo={() => item.source==='local'?open(item):setInfoItem(item)} onHold={() => item.source==='local'?open(item):setHeldItem(item)} favorite={() => favorite(item)} />;
          })}</div>}
        {oversized&&!remoteWindow && <div role="group" aria-label="Catalog page" className="browse-actions">
          <Button disabled={pageOffset===0} onClick={()=>setPageCursor({key:pageKey,offset:0})}>First page</Button>
          <Button disabled={pageOffset===0} onClick={()=>setPageCursor({key:pageKey,offset:Math.max(0,pageOffset-catalogPageSize)})}>Previous page</Button>
          <span role="status">Page {Math.floor(pageOffset/catalogPageSize)+1}{!query && count!==undefined ? ' of '+Math.max(1,Math.ceil(count/catalogPageSize)) : ''}</span>
          <Button disabled={result.loading || result.done || (!query && count!==undefined && pageOffset+catalogPageSize>=count)} onClick={()=>setPageCursor({key:pageKey,offset:pageOffset+catalogPageSize})}>Next page</Button>
          {!query && count!==undefined && <Button disabled={pageOffset+catalogPageSize>=count} onClick={()=>setPageCursor({key:pageKey,offset:Math.max(0,Math.floor((count-1)/catalogPageSize)*catalogPageSize)})}>Last page</Button>}
        </div>}
        {more && <BrowseLoadMarker shown={result.value?.length ?? 0} batchSize={catalogPageSize} busy={result.loading} loadMore={() => setLimit(value => value + catalogPageSize)} />}
      </section>
      {live && <section className="live-preview" data-browse-pane="preview">{channel && previewEnabled ? <LivePreviewPanel api={api} channel={channel} playback={playback} full={full} openFullscreen={button => enterFullscreen(channel, button)} exitFullscreen={exitFullscreen} back={selected ? back : undefined} cycle={(direction, preserveButton) => void cycle(direction, preserveButton)} revisions={revisions} retry={retry} capabilities={capabilities} notice={notice} openDownloads={openDownloads} openCatchup={openCatchup} favorite={favorite} /> : <Empty>{!previewEnabled ? 'Select a channel to preview.' : result.loading ? 'Loading channels…' : 'No channels available.'}</Empty>}</section>}
    </div>{infoItem && <CatalogTitleInformation item={infoItem} api={api} grantId={grantId} revision={revisions.catalog} close={() => setInfoItem(undefined)} />}
    {heldItem && (heldItem.kind !== 'live' ? <CatalogTitleMenu item={heldItem} grantId={grantId} api={api} revisions={revisions}
      transfers={!!capabilities.value?.transfers} play={play} favorite={favorite} refreshTopic={refreshTopic}
      openDownloads={openDownloads} notice={notice} close={() => setHeldItem(undefined)} />
      : <ActionDialog title={heldItem.title} subtitle="Live TV" close={() => setHeldItem(undefined)} actions={[
      { label: heldItem.favorite ? 'Remove from favourites' : 'Add to favourites', primary: true, run: () => { const item = heldItem; setHeldItem(undefined); favorite(item); } },
    ]} />)}{editing && <CategoryEditor api={api} kind={kind} categories={editorCategories} close={() => setEditing(false)} retry={retry}
      onHidden={id => { if (category === id) change(''); }} />}</>;
}

function CategoryEditor({ api, kind, categories, close, retry, onHidden }: {
  api: ServerApi; kind: ServerKind; categories: { value?: ServerCategory[]; loading: boolean; error?: string };
  close: () => void; retry: () => void; onHidden: (id: string) => void;
}) {
  const [saving, setSaving] = useState<string>();
  const [error, setError] = useState('');
  const [updated, setUpdated] = useState<Record<string, boolean>>({});
  useBackLayer(true, close);
  async function change(id: string, hidden: boolean) {
    if (saving) return;
    setSaving(id);
    setError('');
    try {
      await api.categoryVisibility(kind, id, hidden);
      setUpdated(values => ({ ...values, [id]: hidden }));
      if (hidden) onHidden(id);
      retry();
    } catch (e) { setError(errorText(e)); }
    finally { setSaving(undefined); }
  }
  async function changeAll(hidden: boolean) {
    const rows = categories.value ?? [];
    const targets = rows.filter(row => (Object.hasOwn(updated, row.id) ? updated[row.id] : row.hidden) !== hidden);
    if (saving || !targets.length) return;
    setSaving('__all__');
    setError('');
    try {
      for (const row of targets) {
        await api.categoryVisibility(kind, row.id, hidden);
        setUpdated(values => ({ ...values, [row.id]: hidden }));
        if (hidden) onHidden(row.id);
      }
      retry();
    } catch (e) { setError(errorText(e)); retry(); }
    finally { setSaving(undefined); }
  }
  const rows = categories.value ?? [];
  const allVisible = rows.length > 0 && rows.every(row => !(Object.hasOwn(updated, row.id) ? updated[row.id] : row.hidden));
  const allHidden = rows.length > 0 && rows.every(row => (Object.hasOwn(updated, row.id) ? updated[row.id] : row.hidden));
  const sectionLabel = kind === 'live' ? 'Live TV' : kind === 'movie' ? 'Movies' : 'TV Shows';
  return <Dialog title="Edit categories" className="category-dialog" close={close} headerActions={<>
    <IconButton label="Select all" disabled={!!saving || !rows.length || allVisible} onClick={() => void changeAll(false)}><CheckCheck /></IconButton>
    <IconButton label="Unselect all" disabled={!!saving || !rows.length || allHidden} onClick={() => void changeAll(true)}><Square /></IconButton>
  </>}>
    <p className="muted">{sectionLabel} · Choose which categories appear in browsing and search.</p>
    {!categories.value && <Status result={categories} retry={retry} />}
    {error && <p role="alert">{error}</p>}
    <div className="checkbox-list">{categories.value?.map(row => {
      const hidden = Object.hasOwn(updated, row.id) ? updated[row.id] : row.hidden;
      return <div key={row.id}><label><input type="checkbox" checked={!hidden} onChange={() => void change(row.id, !hidden)} />
        {row.name}<small className={hidden ? 'muted' : 'good'}>{saving === row.id ? 'Saving…' : hidden ? 'Excluded' : 'Visible'}</small></label></div>;
    })}</div>
    <footer><Button primary onClick={close}>Done</Button></footer>
  </Dialog>;
}

function localDate(day: Date) {
  return [day.getFullYear(), String(day.getMonth()+1).padStart(2,'0'), String(day.getDate()).padStart(2,'0')].join('-');
}

function catchupDays() {
  const today = new Date();
  return Array.from({ length: 7 }, (_, index) => {
    const day = new Date(today);
    day.setDate(today.getDate() - (6 - index));
    const date = localDate(day);
    const short = index === 6 ? 'Today' : day.toLocaleDateString([], { weekday: 'short', day: 'numeric' });
    const heading = index === 6 ? 'Today' : day.toLocaleDateString([], { weekday: 'long', month: 'short', day: 'numeric' });
    return { date, short, heading };
  });
}

function ServerCatchup({ api, revisions, retry, play, favorite, back, notice, openDownloads, grantId, initialChannel, prefKey }: Actions & { initialChannel?: ServerItem; prefKey: string }) {
  const isFavorite = useFavoriteState();
  const days = useMemo(catchupDays, []);
  const access = JSON.stringify([prefKey, revisions.parental, revisions.portals]);
  const [dayIndex, setDayIndex] = useViewState('catchup-day:' + access, 6);
  const [dayChannel, setDayChannel] = useViewState('catchup-day-channel:' + access, '');
  const [selectedId, setSelectedId] = useViewState('catchup-channel:' + access, initialChannel?.id ?? '');
  const [text, setText] = useViewState('catchup-filter:' + access, '');
  const [searchOpen, setSearchOpen] = useViewState('catchup-search:' + access, false);
  const [{ sort, fallback, pinFavorites }, updatePrefs] = useBrowsePreferences(prefKey, 'live', 'channel_number');
  const [archiveRevision, setArchiveRevision] = useState(0);
  const [scanRunning, setScanRunning] = useState(false);
  const refreshRequest = useRef<AbortController | undefined>(undefined);
  const [scanError, setScanError] = useState('');
  const slowScan = useSlowOperation(scanRunning);
  const [heldChannel, setHeldChannel] = useState<ServerItem>();
  const channelList = useRef<HTMLElement>(null);
  const guide = useRef<HTMLElement>(null);
  const searchButton = useRef<HTMLButtonElement>(null);
  const focusRow = useRef(initialChannel ? '.row-main' : '');
  const rowFocusLoad = useRef('');
  const focusSearch = useRef(false);
  const capabilities = useLoad('catchup-capabilities', revisions.portals, () => api.capabilities());
  const tools = capabilities.value?.catchup_tools === true;
  const windowed = capabilities.value?.catchup_window === true;
  const searchVisible = tools && searchOpen;
  const closeSearch = () => {
    setText('');
    setSearchOpen(false);
    focusSearch.current = false;
    requestAnimationFrame(() => searchButton.current?.focus());
  };
  useBackLayer(searchVisible, closeSearch, () => !document.querySelector('dialog[open]'));
  useBackLayer(!!heldChannel, () => setHeldChannel(undefined));

  const query = tools ? text.trim() : '';
  const order: BrowseOrder = sort === 'recent' ? `recent_${fallback}` : sort;
  const options = tools ? { q: query, sort: order, pin_favorites: pinFavorites } : {};
  const revision = revisions.liveCatalog + (revisions.catalogScopes.live ?? 0)
    + (revisions.catalogScopes['live:*'] ?? 0);
  const [reload, setReload] = useState(0);
  const snapshot = JSON.stringify([options, revision, tools && sort === 'recent' ? revisions.history : 0]);
  const recovery = useMemo(() => ({ attempted: false }), [snapshot]);
  const [staleSnapshot, setStaleSnapshot] = useState<typeof recovery>();
  const loadKey = JSON.stringify([snapshot, reload]);
  const recoverWindow = () => {
    if (recovery.attempted) setStaleSnapshot(recovery);
    else {
      recovery.attempted = true;
      if (document.activeElement?.closest('.catch-channels .row')) {
        focusRow.current = document.activeElement.matches('.favorite') ? '.favorite' : '.row-main';
        rowFocusLoad.current = loadKey;
      }
      setReload(value => value + 1);
    }
  };
  const retryChannels = () => {
    setReload(value => value + 1);
    retry();
  };
  const channels = useLoad<{ items: ServerItem[]; page?: CatalogWindow }>(loadKey, 0, async signal => {
    if (!windowed) return { items: (await api.catchupChannels(options, signal)).items };
    const read = async () => {
      const page = await api.catchupWindow({ ...options, offset: 0, anchor: selectedId || undefined }, signal);
      return { items: page.items, page };
    };
    try { return await read(); }
    catch (error) {
      if (signal.aborted || !(error instanceof ServerError) || error.status !== 409 || recovery.attempted) throw error;
      recovery.attempted = true;
      return read();
    }
  }, !!capabilities.value, query ? 200 : 0);
  const [chosen, setChosen] = useState<{ source: typeof channels.value; item: ServerItem }>();
  const stale = staleSnapshot === recovery;
  const page = stale ? undefined : channels.value?.page;
  const available = stale ? [] : channels.value?.items ?? [];
  const channel = chosen && channels.value && chosen.source === channels.value && !stale ? chosen.item
    : available.find(item => item.id === selectedId) ?? available[0];
  const changedChannel = dayChannel !== channel?.id;
  const currentDay = changedChannel ? days.length - 1 : dayIndex;
  const selectedDay = days[currentDay] ?? days[6];
  useLayoutEffect(() => {
    if (!channel || !changedChannel) return;
    setDayChannel(channel.id);
    setDayIndex(days.length - 1);
    guide.current?.scrollTo({ top: 0, behavior: 'instant' });
  }, [channel?.id, changedChannel]);
  useEffect(() => {
    if (channel && channel.id !== selectedId) setSelectedId(channel.id);
  }, [channel?.id, selectedId]);
  useLayoutEffect(() => {
    if (!channel || !focusRow.current || rowFocusLoad.current === loadKey) return;
    if (rowFocusLoad.current && document.activeElement !== document.body && !document.activeElement?.closest('.catch-channels')) {
      focusRow.current = '';
      return;
    }
    const target = channelList.current?.querySelector<HTMLElement>('.selected ' + focusRow.current);
    if (!target) return;
    focusRow.current = '';
    target.focus({ preventScroll: true });
    target.scrollIntoView({ block: 'nearest' });
  }, [channels.value, channel?.id]);

  const guideKey = 'archive:' + (channel?.id ?? '') + ':' + selectedDay.date;
  const lastGuide = useRef<{ key: string; value: ArchiveGuide } | undefined>(undefined);
  const archive = useLoad(guideKey, revisions.archive + archiveRevision, async signal => {
    const value = await api.archive(channel!.id, selectedDay.date, false, signal);
    if (signal.aborted) return value;
    if (value.stale && !value.items.length && lastGuide.current?.key === guideKey) {
      return { ...value, items: lastGuide.current.value.items };
    }
    lastGuide.current = { key: guideKey, value };
    return value;
  }, !!channel, browseSelectionDelay);

  useLayoutEffect(() => {
    setScanRunning(false);
    setScanError('');
    return () => {
      refreshRequest.current?.abort();
      refreshRequest.current = undefined;
    };
  }, [guideKey]);

  const refreshGuide = async () => {
    if (refreshRequest.current || !channel) return;
    const controller = new AbortController();
    refreshRequest.current = controller;
    setScanRunning(true);
    setScanError('');
    try {
      const value = await api.archive(channel.id, selectedDay.date, true, controller.signal);
      if (!controller.signal.aborted) {
        if (value.stale) setScanError(`${channel.title} · ${selectedDay.heading}: The portal returned a stale guide.`);
        else {
          lastGuide.current = { key: guideKey, value };
          setArchiveRevision(value => value + 1);
        }
      }
    } catch (error) {
      if (!controller.signal.aborted) setScanError(`${channel.title} · ${selectedDay.heading}: ${errorText(error)}`);
    } finally {
      if (refreshRequest.current === controller) {
        refreshRequest.current = undefined;
        setScanRunning(false);
      }
    }
  };

  const choose = (item: ServerItem) => {
    setSelectedId(item.id);
    setChosen({ source: channels.value, item });
  };
  const toggleFavorite = (item: ServerItem) => {
    if (document.activeElement?.matches('.catch-channels .favorite')) {
      focusRow.current = '.favorite';
      rowFocusLoad.current = loadKey;
      choose(item);
    }
    favorite(item);
  };
  const formatTime = (seconds: number) => new Date(seconds * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

  const renderChannel=(item:ServerItem)=><div className={channel?.id===item.id?'selected':''} key={item.id}>
          <Row selectOnFocus selected={channel?.id === item.id} focusId={'catchup:' + item.id} title={item.title} detail="Catch-up available" open={() => { if (channel?.id !== item.id) choose(item); }} onHold={() => setHeldChannel(item)}
            trailing={<Favorite title={item.title} active={isFavorite(item)} action={() => toggleFavorite(item)} keyboard />} />
  </div>;
  return <><Heading title="Live TV / Catch-up" browseToolbar="heading" back={back}>
    <div className="browse-actions" role="group" aria-label="Browse actions">
      <IconButton label="Refresh selected catch-up guide" aria-busy={scanRunning} aria-disabled={scanRunning || !channel}
        data-catchup-refresh="" onClick={() => void refreshGuide()}><RefreshCw className={scanRunning ? 'catchup-refresh-spinning' : ''} /></IconButton>
      {tools && <>
        <BrowseOrderControls kind="live" sort={sort} pinFavorites={pinFavorites} favoritesOnly={false} iconOnly
          changeSort={value => updatePrefs({ sort: value })} changePin={value => updatePrefs({ pinFavorites: value })} />
        <IconButton ref={searchButton} label={searchVisible ? 'Hide search' : 'Filter channels'} aria-expanded={searchVisible}
          onClick={() => { if (searchVisible) closeSearch(); else { focusSearch.current = true; setSearchOpen(true); } }}><Search /></IconButton>
      </>}
    </div>
    {searchVisible && <Filter label="Filter channels" value={text} autoFocus={focusSearch.current} onClose={closeSearch} change={setText} />}
  </Heading>
    <div className="catch-layout">
      <aside ref={channelList} className="panel catch-channels" data-browse-pane="categories">
        <h3>Catch-up channels</h3>
        <small>Channels with advertised or verified recordings</small>
        {scanRunning && <small role="status">{slowScan ? 'Still waiting for the portal. You can change channels or leave this screen.' : 'Refreshing selected channel and date…'}</small>}
        {scanError && <small role="alert">{scanError} Previously loaded recordings are retained.</small>}
        <Status result={capabilities} retry={retry} />
        <Status result={stale ? { loading: false, error: 'Catch-up channels changed while loading.' } : channels} retry={retryChannels} />
        <div className="catchup-channel-rows">
          {page && page.total > 100 ? <VirtualCatalog key={loadKey} scopeName="catchup" index={{bounded:false,complete:true,items:[]}} titles={[]} list kind="live"
            api={api} category="" sort={order} pinFavorites={pinFavorites} revision={revision} grantId={grantId}
            initialPage={page} initialOffset={page.anchor ?? 0} rowPitch={60}
            windowLoader={(offset,token,signal)=>api.catchupWindow({...options,offset,revision:token},signal)}
            onStaleWindow={recoverWindow} renderItem={renderChannel} open={choose} favorite={favorite} retry={retryChannels}/>
            : available.length ? <WindowedRows key={loadKey} items={available} identify={item=>item.id} pitch={60} initialId={channel?.id} render={renderChannel} />
            : !stale && channels.value && <Empty>{query ? <>No matching catch-up channels <Button onClick={closeSearch}>Clear search</Button></> : 'No catch-up channels available'}</Empty>}
        </div>
      </aside>
      <section ref={guide} className="panel guide" data-browse-pane="results" aria-busy={archive.loading}>
        {channel ? <>
          <h2>{channel.title}</h2>
          <p className="accent">⌁ Catch-up available</p>
          <CatchupDates days={days.map(entry => ({ key: entry.date, short: entry.short, focusId: 'date:' + entry.date }))}
            currentDay={currentDay} onSelect={setDayIndex} toolbarAttr="results" />
          <h3>{selectedDay.heading} · Recorded programs</h3>
          <Status result={archive} retry={() => setArchiveRevision(value => value + 1)} label="recorded programmes" />
          {archive.value?.stale && <p role="status" className="muted">Showing cached recordings. Refresh from the portal may be pending or unavailable.</p>}
          {archive.value?.items.map(program => {
            const range = `${formatTime(program.start)} – ${formatTime(program.end)}`;
            const selection = { kind: 'catchup', id: channel.id, date: selectedDay.date, program: program.id } as const;
            return <div className="catchup-program" data-tv-color-scope key={program.id}>
              <button className="program" aria-label={`Watch ${program.title}`} title={`Watch ${program.title}`} onClick={() => play(channel, selection, undefined, {
                goLiveItem: channel,
                footerTitle: program.title,
                subtitle: `⌁ CATCH-UP · ${selectedDay.short} · ${range}`,
              })}><span>{range}</span><strong>{program.title}</strong><span className="accent"><Play fill="currentColor" aria-hidden="true" /></span></button>
              {capabilities.value?.transfers === true && <TransferButton api={api} selection={selection}
                label={`Download ${program.title}`} notice={notice} after={openDownloads} />}
            </div>;
          })}
          {!archive.loading && !archive.error && !archive.value?.stale && !archive.value?.items.length && <Empty>No archived programmes for this date.</Empty>}
          <small>Recording availability and retention are provided by your portal.</small>
        </> : <Empty>Select a catch-up channel.</Empty>}
      </section>
    </div>
    {heldChannel && <ActionDialog title={heldChannel.title} subtitle="Catch-up channel" close={() => setHeldChannel(undefined)} actions={[
      { label: isFavorite(heldChannel) ? 'Remove from favourites' : 'Add to favourites', primary: true, run: () => { favorite(heldChannel); setHeldChannel(undefined); } },
    ]} />}
  </>;
}

function TransferButton({ api, selection, label, notice, after }: {
  api: ServerApi; selection: TransferSelection; label: string; notice: (message: string) => void; after: () => void;
}) {
  const [busy,setBusy] = useState(false);
  async function enqueue() {
    if (busy) return;
    setBusy(true);
    try { await api.enqueueTransfer(selection); notice(''); after(); }
    catch (error) { notice(errorText(error)); }
    finally { setBusy(false); }
  }
  return <IconButton data-tv-color="red" className="detail-icon-action" label={busy ? 'Queuing…' : label}
    disabled={busy} aria-busy={busy} onClick={() => void enqueue()}>{selection.kind === 'live' ? <RecordGlyph /> : <DownloadGlyph />}</IconButton>;
}

const transferStatusTabs = ['All', 'Active', 'Completed', 'Queued', 'Failed / canceled'] as const;
const transferTabMatch = (job: Transfer, tab: string) =>
  tab === 'All' || (tab === 'Active' ? ['running', 'stopping'].includes(job.state)
    : tab === 'Completed' ? job.state === 'complete'
    : tab === 'Queued' ? job.state === 'queued'
    : ['failed', 'canceled'].includes(job.state));

function ServerDownloads({ api, revisions, retry, play, notice }: Actions) {
  const isMobile = useIsMobile();
  const [tick, setTick] = useState(0);
  const [busy, setBusy] = useState(false);
  const [tab, setTab] = useViewState<string>('downloads-tab', 'All');
  const [deleting, setDeleting] = useState<Transfer>();
  const capabilities = useLoad('transfer-capabilities', revisions.portals, () => api.capabilities());
  const enabled = capabilities.value?.transfers === true;
  const result = useLoad('transfers', revisions.transfers + tick, () => api.transfers(), enabled);
  const close = () => { if (!busy) setDeleting(undefined); };
  useBackLayer(!!deleting, close);
  const allItems = result.value?.items ?? [];
  const hasActive = allItems.some(job => ['queued', 'running', 'stopping'].includes(job.state));
  useEffect(() => {
    if (!enabled || !hasActive) return;
    const timer = window.setInterval(() => setTick(value => value + 1), 2000);
    return () => window.clearInterval(timer);
  }, [enabled, hasActive]);
  async function change(job: Transfer, action: 'stop' | 'retry' | 'delete') {
    if (busy) return;
    setBusy(true);
    try {
      if (action === 'delete' && ['queued', 'running'].includes(job.state)) {
        await api.changeTransfer(job.id, 'stop');
        if (job.state === 'queued') await api.removeTransfer(job.id);
        setDeleting(undefined);
        setTick(value => value + 1);
        notice(job.state === 'queued' ? '' : 'Transfer is stopping. Delete it once it has stopped.');
        return;
      }
      if (action === 'delete' && job.state === 'stopping') {
        setDeleting(undefined); notice('Transfer is stopping. Delete it once it has stopped.'); return;
      }
      if (action === 'delete') { await api.removeTransfer(job.id); setDeleting(undefined); }
      else await api.changeTransfer(job.id, action);
      setTick(value => value + 1); notice('');
    } catch (e) { notice(errorText(e)); }
    finally { setBusy(false); }
  }
  function open(job: Transfer) {
    if (job.state !== 'complete') return;
    const item: ServerItem = { id: String(job.id), kind: 'movie', title: job.title, parent: null, added: null, favorite: false, watched: false, position: 0 };
    play(item, { kind: 'saved', id: String(job.id) }, undefined, { savedKind: job.kind });
  }
  const size = (bytes: number) => bytes >= 1024 ** 3 ? (bytes / 1024 ** 3).toFixed(2) + ' GB' : (bytes / 1024 ** 2).toFixed(1) + ' MB';
  const completedCount = allItems.filter(job => job.state === 'complete').length;
  const totalBytes = allItems.reduce((sum, job) => sum + job.bytes, 0);
  const items = allItems.filter(job => transferTabMatch(job, tab));
  const stateLabel = (state: Transfer['state']) => ({
    queued: 'Queued', running: 'Downloading', stopping: 'Stopping', complete: 'Completed', failed: 'Failed', canceled: 'Canceled',
  })[state];
  const tabOptions = transferStatusTabs.map((name): [string, string] => [name, name === 'Failed / canceled' ? name : `${name} (${allItems.filter(job => transferTabMatch(job, name)).length})`]);
  return <div className="downloads-page"><Heading title="Downloads" subtitle="Downloads are saved on the media server and available on your devices." hideSubtitleOnMobile />
    <Status result={capabilities} retry={retry} />
    {!capabilities.loading && !capabilities.error && !enabled && <Empty>Set the server download directory to enable downloads and recordings.</Empty>}
    {enabled && <>
      {isMobile
        ? <div className="panel downloads-mobile-top">
            <div className="downloads-mobile-usage">
              <span>{completedCount} saved · {size(totalBytes)}</span>
              <Meter value={allItems.length ? completedCount / allItems.length : 0} />
            </div>
            <Tabs options={tabOptions} value={tab} change={setTab} label="Filter downloads" />
          </div>
        : <><div className="panel storage">
            <header><strong>Server storage</strong><strong>{completedCount} saved · {size(totalBytes)}</strong></header>
            <Meter value={allItems.length ? completedCount / allItems.length : 0} />
            <small>Shared by profiles on this portal · Captures queue while another stream uses the portal</small>
          </div>
          <Tabs options={tabOptions} value={tab} change={setTab} label="Filter downloads" /></>}
      {result.error && <Status result={result} retry={retry} />}
      {result.loading && !result.value && <Status result={result} retry={retry} />}
      <div className="panel download-list">{items.length ? items.map(job => <div className="download-row" data-transfer-id={job.id} key={job.id}>
        <span className="download-icon">{job.kind === 'live' ? <RecordGlyph /> : <DownloadGlyph />}</span>
        <div><strong>{job.title}</strong>
          {job.archive && <small>{job.archive.channel_title} · {new Date(job.archive.start * 1000).toLocaleString([], {
            dateStyle: 'medium', timeStyle: 'short',
          })}</small>}
          <small>{(job.kind === 'live' ? 'Recording' : 'Download') + (job.error ? ' · ' + job.error : '')}</small></div>
        <div><span className="accent">{job.kind === 'live' && job.state === 'running' ? 'Recording' : stateLabel(job.state)}</span><Meter value={job.state === 'complete' ? 1 : job.state === 'running' ? 0.5 : 0} /><small>{size(job.bytes)}</small></div>
        <div className="download-actions">
          {['queued', 'running'].includes(job.state) && <Button data-transfer-action="stop" data-focus-id={`transfer:${job.id}:stop`} disabled={busy} onClick={() => void change(job, 'stop')}>{job.kind === 'live' && job.state === 'running' ? <><StopRecordingGlyph />Stop recording</> : 'Cancel'}</Button>}
          {job.state === 'complete' && <Button data-transfer-action="play" data-focus-id={`transfer:${job.id}:play`} onClick={() => open(job)}>Play</Button>}
          {job.kind !== 'live' && ['failed', 'canceled'].includes(job.state) && <Button data-transfer-action="retry" data-focus-id={`transfer:${job.id}:retry`} disabled={busy} onClick={() => void change(job, 'retry')}>Retry</Button>}
          <IconButton data-transfer-action="delete" data-focus-id={`transfer:${job.id}:delete`} className="detail-icon-action" label={`Delete ${job.title}`} disabled={busy} onClick={() => setDeleting(job)}><Trash2 /></IconButton>
        </div>
      </div>) : !result.loading && !result.error && <Empty>No downloads or recordings in this view.</Empty>}</div>
    </>}
    {deleting && <Dialog title={['queued', 'running', 'stopping'].includes(deleting.state) ? 'Stop and delete download?' : 'Delete download?'} close={close}><p>{deleting.title}. This removes the saved file for all profiles on this portal.{['running', 'stopping'].includes(deleting.state) ? ' The running transfer will stop first; delete it after stopping finishes.' : ''}</p>
      <footer><Button disabled={busy} onClick={close}>Cancel</Button><Button primary disabled={busy} onClick={() => void change(deleting, 'delete')}>{['queued', 'running', 'stopping'].includes(deleting.state) ? 'Stop transfer' : 'Delete'}</Button></footer>
    </Dialog>}
  </div>;
}

function GuideView({ api, id, revision, onCurrentChange }: { api: ServerApi; id: string; revision: number; retry: () => void; onCurrentChange: (channelId: string, title?: string) => void }) {
  const [guideRetry, setGuideRetry] = useState(0);
  const forceGuide = useRef(false);
  const result = useLoad('epg-' + id, revision + guideRetry, signal => {
    const force = forceGuide.current; forceGuide.current = false;
    return api.epg(id, force, signal);
  });
  const retryGuide = () => { forceGuide.current = true; setGuideRetry(value => value + 1); };
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now() / 1000), 30_000);
    return () => window.clearInterval(timer);
  }, []);
  const time = (seconds: number) => new Date(seconds * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const programs = result.value?.programs ?? [];
  const current = programs.find(program => program.start <= now && now < program.end);
  useEffect(() => { onCurrentChange(id, current?.title); }, [id, current?.title, onCurrentChange]);
  const upcoming = programs.filter(program => program.start > now);
  const range = (program: { start: number; end: number }) => `${time(program.start)} – ${time(program.end)}`;
  return <><Status result={result} retry={retryGuide} label="programme guide" />{result.value?.refresh_failed && !result.error && !result.loading && <p role="alert" className="connection-error">Showing cached guide. {result.value.refresh_message ?? 'The portal could not refresh it.'} <Button onClick={retryGuide}>Retry guide</Button></p>}
    {current && <><p className="muted">{current.title}</p><div className="epg-progress">
      <span>{range(current)}</span><Meter value={(now - current.start) / (current.end - current.start)} /><span className="accent">Live</span>
    </div></>}
    <h3>Upcoming programs</h3>
    {upcoming.length ? upcoming.map((program, i) => <div className="epg-row" key={program.start + ':' + i}><span>{range(program)}</span>{program.title}</div>)
      : !result.loading && !result.error && <Empty>{programs.length ? 'No upcoming programs available' : 'No guide available'}</Empty>}</>;

}

function parseDetails(raw?: string, fallbackTitle?: string) {
  if (!raw?.trim()) return null;
  const fields: Record<string, string> = {};
  const extra: string[] = [];
  for (const line of raw.split(/\r?\n/)) {
    const match = line.match(/^(name|title|description|plot|year|director|actors):\s*(.+)$/i);
    if (match) fields[match[1].toLowerCase()] = match[2].trim();
    else if (line.trim()) extra.push(line.trim());
  }
  const synopsisParts = [fields.plot || fields.description, ...extra].filter(Boolean);
  if (!synopsisParts.length && fields.title && fields.title !== fallbackTitle) synopsisParts.push(fields.title);
  if (!synopsisParts.length && fields.name && fields.name !== fallbackTitle) synopsisParts.push(fields.name);
  return {
    synopsis: synopsisParts.join('\n'),
    year: fields.year,
    director: fields.director,
    cast: fields.actors,
  };
}

function groupSeriesSeasons(episodes: Series['episodes']) {
  const seasons = new Map<string, Series['episodes']>();
  for (const episode of episodes) {
    const list = seasons.get(episode.season);
    if (list) list.push(episode);
    else seasons.set(episode.season, [episode]);
  }
  return seasons;
}

function formatEpisodeLabel(seasons: Map<string, Series['episodes']>, episode: { season: string; id: string; title: string; season_order?: number; episode_order?: number; season_number?: string | number | null; episode_number?: string | number | null }) {
  const seasonIndex = episode.season_number ?? ((episode.season_order ?? [...seasons.keys()].indexOf(episode.season)) + 1);
  const episodeIndex = episode.episode_number ?? ((episode.episode_order ?? (seasons.get(episode.season) ?? []).findIndex(entry => entry.id === episode.id)) + 1);
  return episodeHeading(seasonIndex, episodeIndex, episode.title);
}

type Episode = Series['episodes'][number];

function EpisodePlay({ episode, open, menu }: { episode: Episode; open: () => void; menu: () => void }) {
  const handlers = useHoldAction(open, menu);
  return <button data-focus-id={'episode-play:' + (episode.watch_id ?? JSON.stringify([episode.season, episode.id]))} {...handlers}>
    {episode.title}{episode.position > 0 && !episode.watched && <span className="episode-progress" title={`Partially watched · Resume at ${clock(episode.position)}`}><Clock size={16} aria-label="Partially watched" role="img" /> <small>Resume at {clock(episode.position)}</small></span>}
  </button>;
}

function titleActions(api: ServerApi, item: ServerItem, series: Series | undefined, play: Actions['play'],
  displayed = series?.episodes ?? []) {
  const movie = item.kind === 'movie';
  const episodes = series?.episodes ?? [];
  const incomplete = episodes.filter(episode => !episode.watched && episode.position > 0);
  const resume = incomplete[incomplete.length - 1] ?? episodes.find(episode => !episode.watched) ?? episodes[0];
  const canChangeTitle = movie || (!!series?.complete && displayed.length > 0);
  const watched = movie ? item.watched : canChangeTitle && displayed.every(row => row.watched);
  return {
    canChangeTitle, watched,
    playLabel: movie ? (item.position > 0 ? 'Resume movie' : 'Play movie') : resume ? 'Resume ' + resume.title : 'Resume first episode',
    canPlay: movie || (!!resume && !!(series?.browse || series?.complete)),
    play: () => {
      if (movie) play(item);
      else if (resume) play(item, { kind: 'series', id: item.id, season: resume.season, episode: resume.id },
        formatEpisodeLabel(groupSeriesSeasons(episodes), resume));
    },
    markLabel: 'Mark ' + item.kind + (watched ? ' unwatched' : ' watched'),
    mark: () => movie ? api.markMovie(item.id, !watched) : api.markSeries(item.id, !watched),
    nextLabel: item.watch_next_tracked ? 'Remove from Watch Next' : 'Add to Watch Next',
    toggleNext: () => api.changeWatchNext(item.id, item.watch_next_tracked ? 'hide' : 'add'),
  };
}

function DownloadConfirmation({ title, season, close, download, busy, error }: {
  title: string; season?: number; close: () => void; download: () => void; busy?: boolean; error?: string;
}) {
  return <Dialog title={season ? 'Download season?' : 'Download series?'} close={close}>
    <p>{title}{season ? ` · Season ${season}` : ''}. This will queue the {season ? 'selected season' : 'series'} for download.</p>
    {error && <p role="alert">{error}</p>}
    <footer><Button onClick={close}>Cancel</Button><Button primary disabled={busy} onClick={download}>Download</Button></footer>
  </Dialog>;
}

function TitleInformation({ item, year, parsed, loading, error, close }: {
  item: Media; year?: string; parsed: ReturnType<typeof parseDetails>; loading: boolean; error?: string; close: () => void;
}) {
  const movie = item.kind === 'Movies';
  const Icon = movie ? Film : Clapperboard;
  return <Dialog className={`title-info${item.artwork ? ' with-poster' : ''}`} title={item.title} close={close}>
    {item.artwork && <Artwork item={item} />}
    <div className="title-info-meta"><Icon aria-hidden="true" />{movie ? 'Movie' : 'TV show'}{year && <span>{year}</span>}</div>
    <div className="title-info-body">
      {loading && !parsed ? <p role="status">Loading title information…</p> : <>
        {error && <p role="alert">{error}</p>}
        {parsed?.synopsis ? <><h3>Synopsis</h3><p>{parsed.synopsis}</p></> : !error && <p>Synopsis unavailable.</p>}
        {(parsed?.director || parsed?.cast) && <dl>
          {parsed.director && <><dt>Director</dt><dd>{parsed.director}</dd></>}
          {parsed.cast && <><dt>Cast</dt><dd>{parsed.cast}</dd></>}
        </dl>}
      </>}
    </div>
  </Dialog>;
}

function CatalogTitleInformation({ item, api, grantId, revision, close }: {
  item: ServerItem; api: ServerApi; grantId: string; revision: number; close: () => void;
}) {
  const kind = item.kind === 'movie' ? 'movie' : 'series';
  const details = useLoad('catalog-info-' + item.id, revision, signal => api.details(kind, item.id, signal));
  const parsed = parseDetails(details.value?.details, item.title);
  const presentation = media({ ...item, artwork: details.value?.artwork ?? item.artwork }, grantId, { detail: !!details.value?.artwork });
  return <TitleInformation item={presentation} parsed={parsed} year={parsed?.year || item.year || undefined}
    loading={!details.value && !details.error} error={details.error} close={close} />;
}

function CatalogTitleMenu({ item, grantId, api, revisions, transfers, play, favorite, refreshTopic, notice, openDownloads, close }:
  Pick<Actions, 'grantId' | 'api' | 'revisions' | 'play' | 'favorite' | 'refreshTopic' | 'notice' | 'openDownloads'> &
  { item: ServerItem; transfers: boolean; close: () => void }) {
  const kind: 'movie' | 'series' = item.kind === 'movie' ? 'movie' : 'series';
  const movie = kind === 'movie';
  const isFavorite = useFavoriteState();
  const watch = useLoad('menu-watch', revisions.series, () => api.watch(kind, item.id));
  const series = useLoad('menu-series', revisions.series, signal => api.browseSeries(item.id, true, signal), !movie);
  const current = { ...item, ...watch.value, id: item.id, kind };
  const actions = titleActions(api, current, series.value, play);
  const [panel, setPanel] = useState<'menu' | 'download' | 'info'>('menu');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  async function run(change: () => Promise<unknown>, after: () => void) {
    if (busy) return;
    setBusy(true);
    try { await change(); close(); after(); }
    catch (e) { setError(errorText(e)); setBusy(false); }
  }
  const changed = () => refreshTopic('watch', item);
  const download = () => void run(() => api.enqueueTransfer({ kind, id: item.id }), () => { notice(''); openDownloads(); });
  if (panel === 'download') return <DownloadConfirmation title={item.title} close={close} download={download} busy={busy} error={error} />;
  if (panel === 'info') return <CatalogTitleInformation item={current} api={api} grantId={grantId} revision={revisions.catalog} close={close} />;
  return <ActionDialog title={item.title} subtitle={movie ? 'Movie' : 'TV show'} close={close}
    busy={busy} error={error || watch.error || series.error}
    note={!movie && series.value && !actions.canChangeTitle ? 'Load all episodes in details to mark or download the entire series.' : undefined}
    actions={[
      { label: isFavorite(current) ? 'Remove from favourites' : 'Add to favourites', primary: true, remoteColor: 'yellow',
        run: () => { close(); favorite(current); } },
      { label: movie ? actions.playLabel : 'Resume', disabled: !actions.canPlay, run: () => { close(); actions.play(); } },
      ...(transfers ? [{ label: 'Download ' + kind, remoteColor: 'red' as const, disabled: !actions.canChangeTitle,
        run: () => movie ? download() : setPanel('download') }] : []),
      { label: actions.markLabel, remoteColor: 'green', disabled: movie ? !watch.value : !actions.canChangeTitle,
        run: () => void run(actions.mark, changed) },
      ...(!movie ? [{ label: actions.nextLabel, disabled: !watch.value, run: () => void run(actions.toggleNext, changed) }] : []),
      { label: 'Title information', remoteColor: 'blue', run: () => setPanel('info') },
    ]} />;
}

function LocalEditor({api,kind,id,close,saved}:{api:ServerApi;kind:string;id:string;close:()=>void;saved:()=>void}) {
  const [revision,reload]=useState(0);
  const result=useLoad('edit-'+id,revision,()=>api.localEdits(kind,id));
  const [draft,setDraft]=useState<Record<string,unknown>>({});
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState('');
  const cancel=()=>{if(!busy)close();};
  useBackLayer(true,cancel);
  const edits={...result.value?.edits,...draft};
  const set=(key:string,value:unknown)=>setDraft(prev=>({...prev,[key]:value}));
  async function save(){
    setBusy(true);
    try {
      const body=Object.fromEntries(Object.entries(edits).filter(([,v])=>v!=null && v!==false && v!==''));
      if(typeof body.genres==='string')body.genres=body.genres.split(',').map(g=>g.trim()).filter(Boolean);
      if(body.year!=null)body.year=Number(body.year);
      await api.saveLocalEdits(kind,id,body);
      saved();
    } catch(e){setError(errorText(e));setBusy(false);}
  }
  function upload(key:string,file?:File){
    if(!file)return;
    if(file.size>2097152 || !['image/png','image/jpeg','image/webp'].includes(file.type)){
      setError('Choose a JPEG, PNG or WebP up to 2 MiB.');return;
    }
    const reader=new FileReader();
    setBusy(true);
    reader.onload=()=>{set(key,reader.result);setError('');};
    reader.onerror=()=>setError('Cannot read image.');
    reader.onloadend=()=>setBusy(false);
    reader.readAsDataURL(file);
  }
  return <Dialog title="Edit details" className="local-library-dialog" close={cancel}>
    <Status result={result} retry={()=>reload(n=>n+1)}/>
    {result.value && <div className="metadata-fields">
      {['title','year','plot','genres','poster','backdrop'].map(key=>{
        const isArt=key==='poster'||key==='backdrop';
        const label=key==='plot'?'Synopsis':key[0].toUpperCase()+key.slice(1);
        const fieldId=`metadata-field-${key}`;
        const edited=edits[key];
        const hasEdit=isArt ? (edited===true || typeof edited==='string') : edited!=null;
        const value=isArt ? edited : (edited??result.value?.base[key]??'');
        const props={id:fieldId,value:Array.isArray(value)?value.join(', '):String(value),onChange:(e:{target:{value:string}})=>set(key,e.target.value)};
        return <div className="metadata-field" key={key}>
          <div className="metadata-field-head">
            <label htmlFor={fieldId} className="editor-field-label">{label}</label>
            <Button className="metadata-reset" aria-label={`Reset ${label}`} disabled={busy||!hasEdit} onClick={()=>set(key,null)}>Reset</Button>
          </div>
          {isArt?<>
            {typeof value==='string' && value.startsWith('data:') && <img className="metadata-preview" src={value} alt={label+' preview'}/>}
            {value===true && <span className="muted metadata-saved-note">Custom {key} saved</span>}
            <input id={fieldId} type="file" accept="image/png,image/jpeg,image/webp" disabled={busy} onChange={e=>upload(key,e.target.files?.[0])}/>
          </>:key==='plot'?<textarea rows={3} {...props}/>:<input {...props} type={key==='year'?'number':'text'}/>}
        </div>;
      })}
    </div>}
    {error && <p role="alert">{error}</p>}
    <footer><Button disabled={busy} onClick={cancel}>Cancel</Button><Button primary disabled={busy||!result.value} onClick={save}>Save</Button></footer>
  </Dialog>;
}

function LocalTitleDetails({api,grantId,item,play,favorite,back,revisions,retry,refreshTopic,notice,episodeOrderKey}:Actions & {item:ServerItem;episodeOrderKey:string}){
  const isFavorite=useFavoriteState();
  const kind=item.kind==='movie'?'movie':'series';
  const manager=useLoad('edit-capability',revisions.catalog,()=>api.capabilities());
  const [editing,setEditing]=useState(false);
  const [saved,setSaved]=useState(0);
  const result=useLoad('local-details-'+item.id,revisions.series+revisions.catalog+saved,()=>api.localDetails(kind,item.id));
  const title=result.value;
  const [busy,setBusy]=useState(false);
  const busyRef=useRef(false);
  const [synopsisExpanded,setSynopsisExpanded]=useState(false);
  const [showTitleInfo,setShowTitleInfo]=useState(false);
  const [season,setSeason]=useViewState('local-season-'+item.id,'');
  const [reverseEpisodes,setReverseEpisodes]=useState(()=>localStorage.getItem(episodeOrderKey)!=='oldest');
  const [choice,setChoice]=useState<{selection:Selection;label?:string;versions:NonNullable<ServerItem['versions']>}>();
  const [target,setTarget]=useState<LocalEpisode>();
  const [episodeError,setEpisodeError]=useState('');
  const [pendingMark,setPendingMark]=useState<{watched?:boolean;watch_next_tracked?:boolean;season?:string;episode?:string}>();
  useBackLayer(showTitleInfo,()=>setShowTitleInfo(false));
  useBackLayer(!!choice,()=>setChoice(undefined));
  useBackLayer(!!target,()=>{if(!busy){setTarget(undefined);setEpisodeError('');}});

  const current:ServerItem={
    ...item,
    ...(title?{title:title.title,year:title.year,watched:title.watched,position:title.position,favorite:title.favorite,watch_next_tracked:title.watch_next_tracked}:{}),
    watched:pendingMark?.watched??title?.watched??item.watched,
    watch_next_tracked:pendingMark?.watch_next_tracked??title?.watch_next_tracked??item.watch_next_tracked,
  };
  const highlighted=isFavorite(current);
  const available=title?.available!==false;

  const seasons=useMemo(()=>title?.seasons??[],[title?.seasons]);
  const seasonOrder=useMemo(()=>reverseEpisodes?[...seasons].reverse():seasons,[seasons,reverseEpisodes]);
  const currentSeasonObj=seasons.find(s=>s.id===season)??seasonOrder[0];
  const currentSeasonId=currentSeasonObj?.id;
  const allEpisodes=useMemo(()=>seasons.flatMap(s=>s.episodes),[seasons]);
  const regularEpisodes=useMemo(()=>seasons.filter(s=>!s.is_special).flatMap(s=>s.episodes),[seasons]);
  const nextEpisode=regularEpisodes.find(e=>!e.watched&&(e.position??0)>0)??regularEpisodes.find(e=>!e.watched)??regularEpisodes[0]??allEpisodes[0];
  const rawEpisodes=currentSeasonObj?.episodes??[];
  const displayedEpisodes=useMemo(()=>{
    if(pendingMark?.watched===undefined)return rawEpisodes;
    const watched=pendingMark.watched;
    return rawEpisodes.map(e=>(!pendingMark.season||e.season===pendingMark.season)&&(!pendingMark.episode||e.id===pendingMark.episode)?{...e,watched}:e);
  },[rawEpisodes,pendingMark]);
  const orderedEpisodes=useMemo(()=>reverseEpisodes?[...displayedEpisodes].reverse():displayedEpisodes,[displayedEpisodes,reverseEpisodes]);
  const seasonWatched=displayedEpisodes.length>0&&displayedEpisodes.every(e=>!!e.watched);

  async function mark(patch:NonNullable<typeof pendingMark>,request:()=>Promise<unknown>){
    if(busyRef.current)return;
    busyRef.current=true;setBusy(true);setPendingMark(patch);
    try{await request();refreshTopic('watch',item);notice('');}
    catch(e){notice(errorText(e));}
    finally{setPendingMark(undefined);busyRef.current=false;setBusy(false);}
  }
  function start(selection:Selection,versions:ServerItem['versions'],label?:string){
    if(versions&&versions.length>1){setChoice({selection,versions,label});return;}
    play(current,selection,label);
  }
  function playEpisode(e:LocalEpisode){
    start({kind:'series',id:item.id,season:e.season,episode:e.id,source:'local'},e.versions,episodeHeading(seasons.find(s=>s.id===e.season)?.number,e.episode_start??e.number,e.title));
  }
  function playPrimary(){
    if(!available)return;
    if(kind==='movie')start({kind:'movie',id:item.id,source:'local'},title?.versions);
    else if(nextEpisode)playEpisode(nextEpisode);
  }
  const toggleEpisodeOrder=()=>{
    const next=!reverseEpisodes;
    localStorage.setItem(episodeOrderKey,next?'newest':'oldest');
    setReverseEpisodes(next);
  };
  const toEpisode=(e:LocalEpisode):Episode=>({
    season:e.season,id:e.id,watch_id:JSON.stringify([item.id,e.season,e.id]),
    title:e.number&&!e.title.toLowerCase().includes('e'+e.number)?`${e.number} · ${e.title}`:e.title,
    watched:!!e.watched,position:e.position??0,favorite:false,
  });

  const displayTitle=title?.title||item.title;
  const presentation=media({...current,title:displayTitle},grantId);
  const year=title?.year||current.year||undefined;
  const totals=title&&kind==='series'?`${seasons.length} ${seasons.length===1?'season':'seasons'} · ${allEpisodes.length} ${allEpisodes.length===1?'episode':'episodes'}`:undefined;
  const playLabel=kind==='movie'?(current.position>0&&!current.watched?'Resume':'Play'):(nextEpisode?(nextEpisode.position&&!nextEpisode.watched?`Resume ${nextEpisode.title}`:`Play ${nextEpisode.title}`):'Play');
  const markLabel=current.watched?'Mark unwatched':'Mark watched';
  const nextLabel=current.watch_next_tracked?'Remove from Watch Next':'Add to Watch Next';
  const genres=title?.genres?.length?title.genres.join(', '):undefined;
  const synopsis=title?.plot||undefined;
  const parsed=synopsis||year||genres?{year:year?String(year):'',synopsis:synopsis??'',director:'',cast:genres??''}:null;

  return <div onKeyDown={event=>{
    if(!isTv||event.key!=='ColorF3Blue'||event.defaultPrevented||event.repeat||event.altKey||event.ctrlKey||event.metaKey||document.querySelector('dialog[open]'))return;
    event.preventDefault();
    setShowTitleInfo(true);
  }}>
    <Heading title={displayTitle} back={back}/>
    {editing && <LocalEditor api={api} kind={kind} id={item.id} close={()=>setEditing(false)}
      saved={()=>{setEditing(false);setSaved(n=>n+1);retry();}}/>}
    <section data-tv-color-scope className={'detail-hero '+(kind==='movie'?'movie-hero':'')}>
      <Artwork key={saved+revisions.catalog} item={presentation}/>
      <div>
        <h2>{displayTitle}</h2>
        <p className="muted">{[year,totals,!available?'Offline':undefined,presentation.meta].filter(Boolean).join(' · ')}</p>
        <div className="actions detail-actions">
          <IconButton autoFocus data-focus-id="detail-play" className="detail-icon-action" label={playLabel}
            aria-disabled={!available||(kind==='series'&&!nextEpisode)} onClick={playPrimary}><Play fill="currentColor"/></IconButton>
          {manager.value?.local_categories===true && <IconButton data-focus-id="detail-edit" className="detail-icon-action" label="Edit details" onClick={()=>setEditing(true)}><Edit3/></IconButton>}
          <IconButton data-tv-color="yellow" data-focus-id="detail-favorite" className={`favorite detail-icon-action ${highlighted?'is-favorite':''}`}
            label={highlighted?`Remove ${displayTitle} from favourites`:`Add ${displayTitle} to favourites`} aria-pressed={highlighted}
            onClick={()=>favorite(current)}><Heart fill={highlighted?'currentColor':'none'}/></IconButton>
          <IconButton data-tv-color="green" data-focus-id="detail-watched" className={`detail-icon-action ${current.watched?'selected':''}`}
            label={markLabel} aria-pressed={!!current.watched} aria-disabled={busy||!title} aria-busy={busy} disabled={!title}
            onClick={()=>void mark({watched:!current.watched},()=>api.localMark(kind,item.id,!current.watched))}>{current.watched?<Eye/>:<EyeOff/>}</IconButton>
          {kind==='series'&&<IconButton data-focus-id="detail-watch-next" className={`detail-icon-action ${current.watch_next_tracked?'selected':''}`}
            label={nextLabel} aria-pressed={!!current.watch_next_tracked} aria-disabled={busy||!title} aria-busy={busy}
            onClick={()=>{if(title)void mark({watch_next_tracked:!current.watch_next_tracked},()=>api.changeWatchNext(item.id,current.watch_next_tracked?'hide':'add','local'));}}><WatchNextGlyph/></IconButton>}
          {isTv&&<IconButton data-tv-color="blue" tabIndex={-1} className="detail-icon-action" label="Title information" onClick={()=>setShowTitleInfo(true)}><Info/></IconButton>}
        </div>
        <Status result={result} retry={retry} label="title details"/>
        {!available&&<p role="status" className="muted">Media folder offline</p>}
        {(synopsis||year||genres)&&<section className="title-details" aria-label="Title details">
          {synopsis&&<><h3>Synopsis</h3><p id="local-synopsis" className={`synopsis${kind==='series'&&!synopsisExpanded?' synopsis-collapsed':''}`} style={{whiteSpace:synopsisExpanded||kind==='movie'?'pre-wrap':undefined}}>{synopsis}</p>
            {kind==='series'&&<button className="synopsis-toggle" aria-expanded={synopsisExpanded} aria-controls="local-synopsis" onClick={()=>setSynopsisExpanded(v=>!v)}>{synopsisExpanded?'Show less':'Show more'}</button>}</>}
          {(year||genres)&&(kind==='movie'||synopsisExpanded||!synopsis)&&<dl className="credits">
            {year&&<><dt>Year</dt><dd>{year}</dd></>}
            {genres&&<><dt>Genres</dt><dd>{genres}</dd></>}
          </dl>}
        </section>}
      </div>
    </section>
    {kind==='series'&&<div className="episode-layout">
      <div className="panel season-list">
        <header><h4>Seasons{title&&` (${seasons.length})`}</h4></header>
        {seasonOrder.map(s=><Button selectOnFocus key={s.id} data-focus-id={'season:'+s.id} primary={s.id===currentSeasonId} aria-pressed={s.id===currentSeasonId}
          onClick={()=>setSeason(s.id)}>{s.title}<span>{s.episodes.length} {s.episodes.length===1?'episode':'episodes'}</span></Button>)}
      </div>
      <div className="panel episode-list">
        <header>
          <h4>{currentSeasonObj?`${currentSeasonObj.title} · Episodes (${displayedEpisodes.length})`:'Episodes'}</h4>
          <div className="season-actions" data-tv-color-scope>
            {currentSeasonId&&<IconButton data-tv-color="green" data-focus-id="season-watched" className={`detail-icon-action ${seasonWatched?'selected':''}`}
              label={seasonWatched?'Mark season unwatched':'Mark season watched'} aria-pressed={seasonWatched}
              aria-disabled={busy} aria-busy={busy} disabled={!displayedEpisodes.length}
              onClick={()=>void mark({watched:!seasonWatched,season:currentSeasonId},()=>api.localMark('season',item.id,!seasonWatched,currentSeasonId))}>{seasonWatched?<Eye/>:<EyeOff/>}</IconButton>}
            {currentSeasonId&&<Button data-focus-id="episode-order" aria-pressed={reverseEpisodes} onClick={toggleEpisodeOrder}>{reverseEpisodes?'Oldest first':'Newest first'}</Button>}
          </div>
        </header>
        <div className="episode-rows">
          {orderedEpisodes.map(e=>{
            const ep=toEpisode(e);
            return <div className="episode" data-tv-color-scope key={e.id}>
              <EpisodePlay episode={ep} open={()=>{if(available)playEpisode(e);}} menu={()=>setTarget(e)}/>
              <IconButton data-tv-color="green" data-focus-id={'episode-watched:'+ep.watch_id} className={`detail-icon-action ${e.watched?'selected':''}`}
                label={e.watched?`Mark ${e.title} unwatched`:`Mark ${e.title} watched`} aria-pressed={!!e.watched} aria-disabled={busy} aria-busy={busy}
                onClick={()=>void mark({watched:!e.watched,season:e.season,episode:e.id},()=>api.localMark('episode',item.id,!e.watched,e.season,e.id))}>{e.watched?<Eye/>:<EyeOff/>}</IconButton>
            </div>;
          })}
        </div>
        {!displayedEpisodes.length&&!result.loading&&!result.error&&<Empty>No episodes indexed in this season.</Empty>}
      </div>
    </div>}
    {showTitleInfo&&<TitleInformation item={presentation} year={year} parsed={parsed} loading={result.loading} error={result.error} close={()=>setShowTitleInfo(false)}/>}
    {choice&&<ActionDialog title="Choose version" subtitle={choice.label??displayTitle} close={()=>setChoice(undefined)}
      actions={choice.versions.map((v,i)=>({label:v.label||'Version '+(i+1),run:()=>{setChoice(undefined);play(item,{...choice.selection,version:v.id},choice.label);}}))}/>}
    {target&&<ActionDialog title={target.title} subtitle={currentSeasonObj?.title??''} busy={busy} error={episodeError}
      note={target.plot??undefined} close={()=>{setTarget(undefined);setEpisodeError('');}}
      actions={[
        ...(available?[{label:'Play',run:()=>{const row=target;setTarget(undefined);playEpisode(row);}}]:[]),
        {label:target.watched?'Mark unwatched':'Mark watched',remoteColor:'green',run:()=>{
          const row=target;
          void mark({watched:!row.watched,season:row.season,episode:row.id},()=>api.localMark('episode',item.id,!row.watched,row.season,row.id)).then(()=>setTarget(undefined));
        }},
      ]}/>}
  </div>;
}

function ServerDetails({ api, grantId, revisions, retry, refreshTopic, play, favorite, back, item, initialEpisode, notice, openDownloads, episodeOrderKey }: Actions & {
  item: ServerItem; initialEpisode?: { season: string; episode: string }; episodeOrderKey: string;
}) {
  const isFavorite = useFavoriteState();
  const kind = item.kind === 'movie' ? 'movie' : 'series';
  const capabilities = useLoad('details-capabilities', 0, () => api.capabilities());
  const transfersEnabled = capabilities.value?.transfers === true;
  const details = useLoad('details-' + item.id, revisions.catalog, signal => api.details(kind, item.id, signal));
  const watch = useLoad('watch-' + item.id, revisions.series, () => api.watch(kind, item.id));
  const [seriesPoll, setSeriesPoll] = useState(0);
  const [season, setSeason] = useViewState('server-season', initialEpisode?.season ?? '');
  const [initialEpisodeFocused, setInitialEpisodeFocused] = useViewState('server-episode-focused', false);
  const [reverseEpisodes, setReverseEpisodes] = useState(() => localStorage.getItem(episodeOrderKey) !== 'oldest');
  const series = useLoad('series-' + item.id, revisions.series + seriesPoll, signal => api.browseSeries(item.id, reverseEpisodes, signal), kind === 'series');
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);
  const episodeRows = useRef<HTMLDivElement>(null);
  const [windowStart, setWindowStart] = useViewState('server-episode-window', 0);
  const lastSeason = useRef<string | undefined>(undefined);
  const pendingRowFocus = useRef<{ index: number; column: number } | undefined>(undefined);
  const scrollInitialCenter = useRef(false);
  const [synopsisExpanded, setSynopsisExpanded] = useState(false);
  const [downloadSelection, setDownloadSelection] = useState<Exclude<TransferSelection, { kind: 'catchup' }> | null>(null);
  const [pendingMark, setPendingMark] = useState<{ watched?: boolean; watch_next_tracked?: boolean; season?: string; episode?: string }>();
  const current = { ...(watch.value ?? item), watched: pendingMark?.watched ?? (watch.value ?? item).watched,
    watch_next_tracked: pendingMark?.watch_next_tracked ?? (watch.value ?? item).watch_next_tracked };
  const displayedEpisodes = useMemo(() => {
    const rows = series.value?.episodes ?? [];
    if (pendingMark?.watched === undefined) return rows;
    const watched = pendingMark.watched;
    return rows.map(row => (!pendingMark.season || row.season === pendingMark.season) &&
      (!pendingMark.episode || row.id === pendingMark.episode) ? { ...row, watched } : row);
  }, [series.value?.episodes, pendingMark]);
  const seasons = useMemo(() => {
    const grouped = groupSeriesSeasons(displayedEpisodes);
    if (!series.value?.browse || !series.value.seasons) return grouped;
    const ordered = new Map<string, Series['episodes']>();
    for (const entry of series.value.seasons) ordered.set(entry.id, grouped.get(entry.id) ?? []);
    for (const [id, rows] of grouped) if (!ordered.has(id)) ordered.set(id, rows);
    return ordered;
  }, [displayedEpisodes, series.value?.browse, series.value?.seasons]);
  const seasonOrder = useMemo(() => {
    const entries = [...seasons.entries()];
    return reverseEpisodes ? entries.reverse() : entries;
  }, [seasons, reverseEpisodes]);
  const currentSeason = seasons.has(season) ? season : seasonOrder[0]?.[0];
  const seasonRank = (id: string) => (series.value?.seasons?.find(entry => entry.id === id)?.rank
    ?? seasons.get(id)?.[0]?.season_order ?? [...seasons.keys()].indexOf(id)) + 1;
  const scopeMode = series.value?.browse === true;
  const scopeStatus = series.value?.seasons?.find(entry => entry.id === currentSeason)?.refresh;
  const pending = (state?: string) => state === 'queued' || state === 'running';
  const scopePending = pending(scopeStatus?.state) || pending(series.value?.seasons_refresh?.state);
  const fullPending = pending(series.value?.full_refresh?.state);
  const anyRefresh = scopePending || fullPending || !!series.value?.seasons?.some(entry => pending(entry.refresh.state));
  const [scopeError, setScopeError] = useState('');
  useEffect(() => {
    if (!scopeMode) return;
    let stopped = false;
    let handle: string | undefined;
    void api.refreshSeriesScope(item.id, undefined, false, false, reverseEpisodes).then(result => {
      handle = result.id;
      if (stopped) { if (handle) void api.cancelSeriesRefresh(handle).catch(() => {}); return; }
      setSeriesPoll(n => n + 1);
    }, error => { if (!stopped) setScopeError(errorText(error)); });
    return () => { stopped = true; if (handle) void api.cancelSeriesRefresh(handle).catch(() => {}); };
  }, [api, item.id, scopeMode, reverseEpisodes]);
  useEffect(() => {
    if (!scopeMode || !currentSeason) return;
    let stopped = false;
    let handle: string | undefined;
    setScopeError('');
    void api.refreshSeriesScope(item.id, currentSeason, false, false, reverseEpisodes).then(result => {
      handle = result.id;
      if (stopped) { if (handle) void api.cancelSeriesRefresh(handle).catch(() => {}); return; }
      setSeriesPoll(n => n + 1);
    }, error => { if (!stopped) setScopeError(errorText(error)); });
    return () => { stopped = true; if (handle) void api.cancelSeriesRefresh(handle).catch(() => {}); };
  }, [api, item.id, scopeMode, currentSeason, reverseEpisodes]);
  useEffect(() => {
    if (!scopeMode || !anyRefresh || series.loading) return;
    const timer = window.setTimeout(() => setSeriesPoll(n => n + 1), 1500);
    return () => window.clearTimeout(timer);
  }, [scopeMode, anyRefresh, series.loading, seriesPoll]);
  const refreshError = scopeError || (scopeStatus?.state === 'failed' ? scopeStatus.error : undefined)
    || (series.value?.seasons_refresh?.state === 'failed' ? series.value.seasons_refresh.error : undefined)
    || (series.value?.full_refresh?.state === 'failed' ? series.value.full_refresh.error : undefined);
  const episodes = useMemo(() => (currentSeason && seasons.get(currentSeason)) || [], [currentSeason, seasons]);
  const orderedEpisodes = useMemo(() => reverseEpisodes ? [...episodes].reverse() : episodes, [episodes, reverseEpisodes]);
  const virtual = orderedEpisodes.length > 200;
  const rowHeight = 64;
  const first = virtual ? Math.max(0, Math.min(windowStart, orderedEpisodes.length - 1) - 12) : 0;
  const end = virtual ? Math.min(first + 48, orderedEpisodes.length) : orderedEpisodes.length;
  useLayoutEffect(() => {
    if (!currentSeason) return;
    const initial = lastSeason.current === undefined;
    lastSeason.current = currentSeason;
    episodeRows.current?.scrollTo({top: initial ? windowStart * rowHeight : 0, behavior: 'instant'});
    if (!initial) setWindowStart(0);
  }, [currentSeason]);
  useLayoutEffect(() => {
    if (!initialEpisode || initialEpisodeFocused) return;
    if (!orderedEpisodes.length || currentSeason !== initialEpisode.season) return;
    const index = orderedEpisodes.findIndex(entry => entry.id === initialEpisode.episode || entry.watch_id === initialEpisode.episode);
    if (index < 0) return;
    setInitialEpisodeFocused(true);
    scrollInitialCenter.current = true;
    pendingRowFocus.current = { index, column: 0 };
    if (virtual && (index >= end || index < first)) {
      if (episodeRows.current) episodeRows.current.scrollTop = index * rowHeight;
      setWindowStart(index);
    }
  }, [initialEpisode, initialEpisodeFocused, currentSeason, orderedEpisodes, first, end, virtual]);
  useLayoutEffect(() => {
    const pending = pendingRowFocus.current;
    if (!pending) return;
    const row = episodeRows.current?.querySelector<HTMLElement>(`[data-episode-index="${pending.index}"]`);
    const buttons = row?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)');
    const target = buttons?.[Math.min(pending.column, buttons.length - 1)];
    if (!target) return;
    pendingRowFocus.current = undefined;
    const center = scrollInitialCenter.current;
    scrollInitialCenter.current = false;
    target.focus({preventScroll: true});
    target.scrollIntoView({block: center ? 'center' : 'nearest', inline: 'nearest', behavior: 'instant'});
  }, [first, end, orderedEpisodes, reverseEpisodes]);
  const toggleEpisodeOrder = () => {
    const next = !reverseEpisodes;
    localStorage.setItem(episodeOrderKey, next ? 'newest' : 'oldest');
    pendingRowFocus.current = {index: 0, column: 0};
    episodeRows.current?.scrollTo({top: 0, behavior: 'instant'});
    setWindowStart(0);
    if (currentSeason) setSeason(currentSeason);
    setReverseEpisodes(next);
    setSeriesPoll(n => n + 1);
  };
  const seasonNumber = currentSeason ? seasonRank(currentSeason) : 0;
  const totals = series.value && `${seasons.size} ${seasons.size === 1 ? 'season' : 'seasons'} · ${series.value.episodes.length} ${series.value.episodes.length === 1 ? 'episode' : 'episodes'}`;
  const actions = titleActions(api, current, series.value, play, displayedEpisodes);
  const playerEpisodeLabel = (episode: Episode) => formatEpisodeLabel(seasons, episode);
  const [target, setTarget] = useState<Episode>();
  const [showTitleInfo, setShowTitleInfo] = useState(false);
  useBackLayer(showTitleInfo, () => setShowTitleInfo(false));
  const targetInfo = target ? episodeInfo(target.title, target.episode_order == null ? undefined : String(target.episode_order + 1)) : undefined;
  const [episodeError, setEpisodeError] = useState('');
  const closeEpisode = () => { setTarget(undefined); setEpisodeError(''); };
  useBackLayer(!!target, () => { if (!busy) closeEpisode(); });
  useBackLayer(!!downloadSelection, () => setDownloadSelection(null));
  function playEpisode(row: Episode) {
    play(item, { kind: 'series', id: item.id, season: row.season, episode: row.id }, playerEpisodeLabel(row));
  }
  async function episodeAction(row: Episode, action: 'restart' | 'mark' | 'start') {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    try {
      if (action === 'start') await api.startFrom(item.id, row.season, row.id);
      else await api.markEpisode(item.id, row.season, row.id, action === 'mark' && !row.watched);
      refreshTopic('watch', item);
      closeEpisode();
      if (action === 'restart') playEpisode(row);
    } catch (e) { setEpisodeError(errorText(e)); }
    finally { busyRef.current = false; setBusy(false); }
  }
  const seasonWatched = episodes.length > 0 && episodes.every(episode => episode.watched);
  async function mark(patch: NonNullable<typeof pendingMark>, change: () => Promise<unknown>) {
    if (busyRef.current) return;
    busyRef.current = true; setBusy(true);
    setPendingMark(patch);
    try { await change(); refreshTopic('watch', item); notice(''); } catch (e) { notice(errorText(e)); }
    finally { setPendingMark(undefined); busyRef.current = false; setBusy(false); }
  }
  async function refresh(scope: 'season' | 'episodes' | 'all' = 'episodes') {
    if (busyRef.current) return;
    busyRef.current = true; setBusy(true);
    try {
      if (scopeMode) {
        setScopeError('');
        if (scope === 'all') await api.refreshSeriesScope(item.id, undefined, true, true, reverseEpisodes);
        else {
          // Manual refresh prioritizes the displayed season, then discovers new seasons.
          if (currentSeason) await api.refreshSeriesScope(item.id, currentSeason, true, false, reverseEpisodes);
          if (scope === 'episodes') await api.refreshSeriesScope(item.id, undefined, true, false, reverseEpisodes);
        }
        setSeriesPoll(n => n + 1);
      } else { await api.refreshSeries(item.id); refreshTopic('series', item); }
      notice('');
    } catch (e) { notice(errorText(e)); }
    finally { busyRef.current = false; setBusy(false); }
  }
  const displayTitle = watch.value?.title || item.title;
  const presentation = media({ ...current, title: displayTitle, artwork: details.value?.artwork ?? current.artwork }, grantId, { detail: !!details.value?.artwork });
  const highlighted = isFavorite(current);
  const parsed = parseDetails(details.value?.details, displayTitle);
  const year = parsed?.year || current.year || undefined;
  return <div onKeyDown={event => {
    if (!isTv || event.key !== 'ColorF3Blue' || event.defaultPrevented || event.repeat || event.altKey || event.ctrlKey || event.metaKey ||
        document.querySelector('dialog[open]')) return;
    event.preventDefault();
    setShowTitleInfo(true);
  }}><Heading title={displayTitle} back={back} /><section data-tv-color-scope className={'detail-hero ' + (kind === 'movie' ? 'movie-hero' : '')}><Artwork item={presentation} /><div>
    <h2>{displayTitle}</h2><p className="muted">{[year, totals, presentation.meta].filter(Boolean).join(' · ')}</p>
    <div className="actions detail-actions">
      <IconButton autoFocus={!initialEpisode} data-focus-id="detail-play" className="detail-icon-action" label={actions.playLabel}
        aria-disabled={!actions.canPlay} onClick={actions.play}><Play fill="currentColor" /></IconButton>
      <IconButton data-tv-color="yellow" data-focus-id="detail-favorite" className={`favorite detail-icon-action ${highlighted ? 'is-favorite' : ''}`} label={highlighted ? `Remove ${displayTitle} from favourites` : `Add ${displayTitle} to favourites`} aria-pressed={highlighted} onClick={() => favorite(current)}>
        <Heart fill={highlighted ? 'currentColor' : 'none'} />
      </IconButton>
      {transfersEnabled && <>
        {kind === 'movie'
          ? <TransferButton api={api} selection={{kind,id:item.id}} label="Download movie" notice={notice} after={openDownloads} />
          : <IconButton data-tv-color="red" className="detail-icon-action" label="Download series" disabled={!actions.canChangeTitle}
              onClick={() => setDownloadSelection({kind,id:item.id})}><DownloadGlyph /></IconButton>}
      </>}
      <IconButton data-tv-color="green" data-focus-id="detail-watched" className={`detail-icon-action ${actions.watched ? 'selected' : ''}`}
        label={actions.markLabel} aria-pressed={actions.watched} aria-disabled={busy} aria-busy={busy} disabled={!actions.canChangeTitle}
        onClick={() => void mark({ watched: !actions.watched }, actions.mark)}>
        {actions.watched ? <Eye /> : <EyeOff />}
      </IconButton>
      {kind === 'series' && <IconButton data-focus-id="detail-watch-next" className={`detail-icon-action ${current.watch_next_tracked ? 'selected' : ''}`}
        label={actions.nextLabel} aria-pressed={!!current.watch_next_tracked} aria-disabled={busy || !watch.value} aria-busy={busy}
        onClick={() => { if (watch.value) void mark({ watch_next_tracked: !current.watch_next_tracked }, actions.toggleNext); }}><WatchNextGlyph /></IconButton>}
      {isTv && <IconButton data-tv-color="blue" tabIndex={-1} className="detail-icon-action" label="Title information" onClick={() => setShowTitleInfo(true)}><Info /></IconButton>}
    </div><Status result={details} retry={retry} label="title details" />
    {(parsed?.synopsis || year || parsed?.director || parsed?.cast) && <section className="title-details" aria-label="Title details">
      {parsed?.synopsis && <><h3>Synopsis</h3><p id="series-synopsis" className={`synopsis${kind === 'series' && !synopsisExpanded ? ' synopsis-collapsed' : ''}`} style={{ whiteSpace: synopsisExpanded || kind === 'movie' ? 'pre-wrap' : undefined }}>{parsed.synopsis}</p>
        {kind === 'series' && <button className="synopsis-toggle" aria-expanded={synopsisExpanded} aria-controls="series-synopsis" onClick={() => setSynopsisExpanded(value => !value)}>{synopsisExpanded ? 'Show less' : 'Show more'}</button>}</>}
      {(year || parsed?.director || parsed?.cast) && (kind === 'movie' || synopsisExpanded || !parsed?.synopsis) && <dl className="credits">
        {year && <><dt>Year</dt><dd>{year}</dd></>}
        {parsed?.director && <><dt>Director</dt><dd>{parsed.director}</dd></>}
        {parsed?.cast && <><dt>Cast</dt><dd>{parsed.cast}</dd></>}
      </dl>}
    </section>}
  </div></section>{kind === 'series' && <><Status result={series} retry={retry} label="episodes" />
    {scopeMode && anyRefresh && <p role="status" className="muted">{fullPending ? 'Refreshing all seasons…' : 'Refreshing selected episodes…'} Cached episodes remain available.</p>}
    {scopeMode && refreshError && <p role="alert">{refreshError} <Button onClick={() => void refresh()}>Retry episodes</Button></p>}
    {scopeMode && !series.value?.complete && !fullPending && <Button onClick={() => void refresh('all')} aria-disabled={busy}>Refresh all seasons</Button>}
    <div className="episode-layout"><div className="panel season-list"><header><h4>Seasons{series.value && ` (${seasons.size})`}</h4>
      <IconButton data-focus-id="refresh-episodes" className="detail-icon-action" label={busy || series.loading || scopePending ? 'Refreshing episodes…' : 'Refresh episodes'} aria-disabled={busy || (!scopeMode && series.loading)} aria-busy={busy || series.loading || scopePending} onClick={() => void refresh()}><RefreshCw /></IconButton></header>
      {seasonOrder.map(([id, seasonEpisodes]) => <Button selectOnFocus key={id} data-focus-id={'season:' + id} primary={id === currentSeason} aria-pressed={id === currentSeason}
        onClick={() => setSeason(id)}>Season {seasonRank(id)}<span>{seasonEpisodes.length} {seasonEpisodes.length === 1 ? 'episode' : 'episodes'}</span></Button>)}</div>
      <div className="panel episode-list"><header><h4>{seasonNumber ? `Season ${seasonNumber} · Episodes (${episodes.length})` : 'Episodes'}</h4>
        <div className="season-actions" data-tv-color-scope>
          {currentSeason && <IconButton data-tv-color="green" data-focus-id="season-watched" className={`detail-icon-action ${seasonWatched ? 'selected' : ''}`} label={seasonWatched ? 'Mark season unwatched' : 'Mark season watched'} aria-pressed={seasonWatched}
            aria-disabled={busy} aria-busy={busy} disabled={!series.value?.complete || !episodes.length}
            onClick={() => void mark({ watched: !seasonWatched, season: currentSeason }, () => api.markSeason(item.id, currentSeason, !seasonWatched))}>{seasonWatched ? <Eye /> : <EyeOff />}</IconButton>}
          {transfersEnabled && currentSeason && <IconButton data-tv-color="red" className="detail-icon-action" label="Download season" disabled={!series.value?.complete}
            onClick={() => setDownloadSelection({kind:'series',id:item.id,season:currentSeason})}><DownloadGlyph /></IconButton>}
          {scopeMode && currentSeason && <IconButton data-focus-id="season-refresh" className="detail-icon-action" label="Refresh season"
            aria-busy={pending(scopeStatus?.state)} aria-disabled={busy || pending(scopeStatus?.state)}
            onClick={() => { if (!pending(scopeStatus?.state)) void refresh('season'); }}><RefreshCw /></IconButton>}
          {currentSeason && <Button data-focus-id="episode-order" aria-pressed={reverseEpisodes} onClick={toggleEpisodeOrder}>{reverseEpisodes ? 'Oldest first' : 'Newest first'}</Button>}
        </div></header>
        {series.value?.refresh_failed && <p role="alert">Could not load all episodes. Showing cached episodes. <Button aria-disabled={busy} onClick={() => void refresh()}>Retry episodes</Button></p>}
        <div ref={episodeRows} className={`episode-rows${virtual ? ' virtual-episode-rows' : ''}`}
          onScroll={event => { if (virtual) setWindowStart(Math.floor(event.currentTarget.scrollTop / rowHeight)); }}
          onKeyDown={event => {
            if (!virtual || !['ArrowUp', 'ArrowDown'].includes(event.key) || event.altKey || event.ctrlKey || event.metaKey) return;
            const row = (event.target as HTMLElement).closest<HTMLElement>('[data-episode-index]');
            if (!row) return;
            const index = Number(row.dataset.episodeIndex);
            const next = index + (event.key === 'ArrowUp' ? -1 : 1);
            if (next < 0 || next >= orderedEpisodes.length) return;
            event.preventDefault();
            const column = Math.max(0, [...row.querySelectorAll('button:not(:disabled)')].indexOf(event.target as HTMLButtonElement));
            const target = episodeRows.current?.querySelector<HTMLElement>(`[data-episode-index="${next}"]`);
            const buttons = target?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)');
            const button = buttons?.[Math.min(column, buttons.length - 1)];
            if (button) { button.focus({preventScroll: true}); button.scrollIntoView({block:'nearest',behavior:'instant'}); }
            else {
              pendingRowFocus.current = {index: next, column};
              event.currentTarget.scrollTop = next * rowHeight;
              setWindowStart(next);
            }
          }}>
        {virtual && <div aria-hidden="true" style={{height:first * rowHeight}} />}
        {orderedEpisodes.slice(first, end).map((episode, offset) => <div className={`episode${initialEpisode && episode.season === initialEpisode.season && (episode.id === initialEpisode.episode || episode.watch_id === initialEpisode.episode) ? ' initial-episode' : ''}`} data-tv-color-scope key={episode.watch_id ?? JSON.stringify([episode.season, episode.id])} data-episode-index={first + offset}>
          <EpisodePlay episode={episode} open={() => playEpisode(episode)} menu={() => setTarget(episode)} />
          <IconButton data-tv-color="green" data-focus-id={'episode-watched:' + (episode.watch_id ?? JSON.stringify([episode.season, episode.id]))} className={`detail-icon-action ${episode.watched ? 'selected' : ''}`} label={episode.watched ? `Mark ${episode.title} unwatched` : `Mark ${episode.title} watched`} aria-pressed={episode.watched} aria-disabled={busy} aria-busy={busy}
            onClick={() => void mark({ watched: !episode.watched, season: episode.season, episode: episode.id }, () => api.markEpisode(item.id, episode.season, episode.id, !episode.watched))}>{episode.watched ? <Eye /> : <EyeOff />}</IconButton>
          {transfersEnabled && <TransferButton api={api} selection={{kind:'series',id:item.id,season:episode.season,episode:episode.id}}
            label={`Download ${episode.title}`} notice={notice} after={() => { retry(); }} />}
        </div>)}
        {virtual && <div aria-hidden="true" style={{height:(orderedEpisodes.length - end) * rowHeight}} />}
        </div>{!episodes.length && !series.loading && !series.error && !scopePending && <Empty>{scopeMode && !currentSeason ? 'No cached seasons yet.' : 'No episodes returned by the portal.'}</Empty>}</div>
    </div></>}
    {showTitleInfo && <TitleInformation item={presentation} year={year} parsed={parsed} loading={details.loading} error={details.error} close={() => setShowTitleInfo(false)} />}
    {target && <ActionDialog title={targetInfo?.label || target.title}
      subtitle={targetInfo?.date ? `${playerEpisodeLabel(target).split('|')[0]} · ${targetInfo.date}` : playerEpisodeLabel(target).split('|')[0]} busy={busy} error={episodeError} close={closeEpisode}
      note={targetInfo?.synopsis}
      actions={[
        { label: 'Play', run: () => { closeEpisode(); playEpisode(target); } },
        ...(target.position > 0 && !target.watched ? [{ label: 'Play from beginning', run: () => void episodeAction(target, 'restart') }] : []),
        { label: target.watched ? 'Mark unwatched' : 'Mark watched', remoteColor: 'green', run: () => void episodeAction(target, 'mark') },
        { label: 'Watch from this episode', run: () => void episodeAction(target, 'start') },
      ]} />}
    {downloadSelection && <DownloadConfirmation title={item.title} season={downloadSelection.season ? seasonNumber : undefined}
      close={() => setDownloadSelection(null)} download={() => {
        void api.enqueueTransfer(downloadSelection).then(() => { setDownloadSelection(null); notice(''); openDownloads(); }, error => notice(errorText(error)));
      }} />}
    </div>;
}

type UnifiedListEntry =
  | { source: 'iptv'; key: string; title: string; updated: number | null; playedAt: number; row: HistoryRow }
  | { source: 'youtube'; key: string; title: string; updated: number | null; playedAt: number; row: YouTubeLibraryItem };

function updatedTimestamp(value: number | null | undefined, published?: string | null): number | null {
  if (typeof value === 'number' && Number.isFinite(value)) return value;
  if (published) {
    const parsed = Date.parse(published);
    if (Number.isFinite(parsed)) return Math.floor(parsed / 1000);
  }
  return null;
}

function compareFavoriteOrder(
  a: { title: string; key: string; updated: number | null },
  b: { title: string; key: string; updated: number | null },
  sort: BaseSort,
): number {
  if (sort === 'updated' || sort === 'updated_asc') {
    const aHas = a.updated !== null;
    const bHas = b.updated !== null;
    if (aHas !== bHas) return aHas ? -1 : 1;
    if (a.updated !== null && b.updated !== null && a.updated !== b.updated) {
      return sort === 'updated' ? b.updated - a.updated : a.updated - b.updated;
    }
    return a.title.localeCompare(b.title) || a.key.localeCompare(b.key);
  }
  if (sort === 'name_desc') return b.title.localeCompare(a.title) || b.key.localeCompare(a.key);
  return a.title.localeCompare(b.title) || a.key.localeCompare(b.key);
}

function ServerList(props: Actions & { page: 'Search' | 'Favorites' | 'Watch History'; prefKey?: string; bridge: ServerBridge; grant: SavedGrant; openChannel:(channel:YouTubeChannel)=>void }) {
  const isFavorite = useFavoriteState();
  const { api, grantId, revisions, retry, open, play, favorite, page, prefKey = 'media-hub-browse:favorites', bridge, grant, openChannel } = props;
  const [text, setText] = useViewState('server-search-text', '');
  const [query, setQuery] = useState(text.trim());
  const [type, setType] = useViewState('server-result-kind', 'All');
  const [remoteQuery,setRemoteQuery] = useViewState('youtube-search-query','');
  const [remoteRevision,setRemoteRevision] = useState(0);
  const [selected,setSelected] = useState<YouTubeVideo>();
  const [actionError,setActionError] = useState('');
  const [{ sort: favSortPref }, updateFavPrefs] = useBrowsePreferences(prefKey, 'favorites');
  const favSort = favSortPref as BaseSort;
  useBackLayer(!!selected,()=>setSelected(undefined));
  useEffect(() => { const timer = window.setTimeout(() => setQuery(text.trim()), 350); return () => window.clearTimeout(timer); }, [text]);
  const isSearch=page==='Search';
  const isHistory=page==='Watch History';
  const isFavorites=page==='Favorites';
  const unifiedAll=!isSearch&&type==='All';
  const activeSort: BaseSort=isFavorites?favSort:'name';
  const status=useLoad('list-youtube-status',revisions.youtube,()=>api.youtubeStatus());
  const connected=status.value?.connected===true;
  const showYouTube=type==='All'||type==='YouTube';
  const listRevision = isFavorites ? revisions.favorites : isHistory ? revisions.history : revisions.movieCatalog + revisions.liveCatalog + revisions.seriesCatalog + Object.values(revisions.catalogScopes).reduce((a,b)=>a+b,0);
  const filterKind=type==='Live TV'?'live':type==='Movies'?'movie':type==='TV Shows'?'series':undefined;
  const listCapabilities=useLoad('result-window-capabilities',0,()=>api.capabilities());
  const sparseResults=listCapabilities.value?.result_windows===true&&!isHistory&&type!=='YouTube'&&(!isSearch||!!query)&&!(isFavorites&&type==='All'&&(connected||status.loading));
  const [localLimit,setLocalLimit]=useState(catalogPageSize);
  useEffect(()=>setLocalLimit(catalogPageSize),[page,query,type,activeSort]);
  const local=useCatalogPages(JSON.stringify([page,query,type,activeSort,revisions.parental,revisions.portals]),listRevision,localLimit,
    ()=>false,async(offset,signal)=>isFavorites?api.favorites(filterKind,offset,false,activeSort,signal,catalogPageSize)
      :query?(await api.search(query,offset,catalogPageSize,filterKind,signal)).items:[],
    type!=='YouTube'&&!isHistory&&!sparseResults);
  const [historyPage,setHistoryPage]=useViewState('history-page',{type:'All',offset:0});
  const historyOffset=historyPage.type===type?historyPage.offset:0;
  const historyBounds=useRef(new Map<number,number>());
  useEffect(()=>{historyBounds.current.clear();},[page,type,listRevision]);
  const history=useLoad('history:'+type+':'+historyOffset,listRevision,()=>api.historyPage(historyOffset,filterKind),isHistory&&type!=='YouTube');
  if(isHistory&&type==='All'&&history.value?.items.length&&history.value.next_offset!=null){
    historyBounds.current.set(historyOffset,history.value.items[history.value.items.length-1].last_played);
  }
  const result=isHistory?{...history,value:history.value?.items}:{...local,value:local.value?.map(item=>({item,episode:null,last_played:0} as HistoryRow))};
  // Remote search is explicitly submitted, avoiding a quota-expensive
  // YouTube search for each keystroke. Local IPTV search stays incremental.
  const youtubeEnabled=connected&&showYouTube&&(!isSearch||!!remoteQuery&&remoteQuery===text.trim());
  const youtube=usePage<YouTubeLibraryItem>([page,remoteQuery].join(':'),youtubeEnabled,async cursor=>{
    if(!isSearch)return api.youtubeLibrary(isFavorites?'favorites':'history',cursor);
    const response=await api.youtubeVideos(undefined,remoteQuery,cursor);
    return {...response,items:response.items.map(video=>({...video,kind:'video' as const}))};
  }, revisions.youtube + remoteRevision);
  const kinds = ['All', 'Live TV', 'Movies', 'TV Shows', 'YouTube'];
  const rows = type==='YouTube'?[]:result.value?.filter(row => type === 'All' || names[row.item.kind] === type) ?? [];
  const sortedYouTubeFavorites = isFavorites
    ? [...youtube.items].sort((a,b)=>compareFavoriteOrder(
        {title:a.title,key:'youtube:'+a.id,updated:a.kind==='channel'?updatedTimestamp(a.updated,a.published):null},
        {title:b.title,key:'youtube:'+b.id,updated:b.kind==='channel'?updatedTimestamp(b.updated,b.published):null},
        favSort))
    : youtube.items;
  const unifiedRows: UnifiedListEntry[] = (() => {
    if (!unifiedAll) return [];
    const entries: UnifiedListEntry[] = rows.map(row => ({
      source: 'iptv',
      key: itemKey(row.item.kind, row.item.id, row.item.source),
      title: row.item.title,
      updated: updatedTimestamp(row.item.updated ?? (typeof row.item.added === 'number' ? row.item.added : null)),
      playedAt: row.last_played ?? 0,
      row,
    }));
    if (connected) {
      let ytList = isFavorites ? sortedYouTubeFavorites : youtube.items;
      if (isHistory) {
        const prevBoundary = historyOffset > 0 ? historyBounds.current.get(historyOffset - 50) : undefined;
        const maxTime = prevBoundary !== undefined ? prevBoundary : (historyOffset > 0 && rows.length ? rows[0].last_played : undefined);
        const minTime = history.value?.next_offset != null && rows.length ? rows[rows.length - 1].last_played : undefined;
        ytList = ytList.filter(item => {
          const playedAt = item.kind === 'video' ? (item.watched_at ?? 0) : 0;
          if (maxTime !== undefined && (prevBoundary !== undefined ? playedAt >= maxTime : playedAt > maxTime)) return false;
          if (minTime !== undefined && playedAt < minTime) return false;
          return true;
        });
      }
      for (const item of ytList) {
        entries.push({
          source: 'youtube',
          key: 'youtube:' + item.id,
          title: item.title,
          updated: item.kind === 'channel' ? updatedTimestamp(item.updated, item.published) : null,
          playedAt: item.kind === 'video' ? (item.watched_at ?? 0) : 0,
          row: item,
        });
      }
    }
    if (isFavorites) entries.sort((a, b) => compareFavoriteOrder(a, b, favSort));
    else if (isHistory) entries.sort((a, b) => b.playedAt - a.playedAt);
    return entries;
  })();
  function submit(){
    const value=text.trim();
    if(!value||new TextEncoder().encode(value).length>200)return;
    if(remoteQuery!==value)setRemoteQuery(value);
    else void youtube.fetchPage();
  }
  function refreshYouTube(){setRemoteRevision(n=>n+1);}
  async function toggleYouTube(row:YouTubeLibraryItem){
    setActionError('');
    if(row.kind!=='channel')return;
    try{await api.setYouTubeChannelFavorite(row.id,!row.favorite);refreshYouTube();}
    catch(e){setActionError(errorText(e));}
  }
  const imageFor=(row:YouTubeLibraryItem)=>row.artwork?(bridge.platform==='android'?'/artwork?'+new URLSearchParams({grant:grant.id,url:row.artwork}):row.artwork):undefined;
  const waitingForSubmit=isSearch&&connected&&showYouTube&&!!text.trim()&&remoteQuery!==text.trim();
  const showLocal=type!=='YouTube';
  const renderLocal=({item,episode,catalog_id}:HistoryRow)=>{
    const image=artwork(grantId,item,{catalogId:catalog_id});
    return <Row key={itemKey(item.kind, item.id, item.source)} focusId={itemKey(item.kind, item.id, item.source)} title={item.title}
      detail={media(item,grantId).meta||names[item.kind]}
      leading={<RowArtwork src={image} fallback={logoArtwork(item)} kind={item.kind}/>}
      open={()=>{if(item.kind==='episode'&&episode&&catalog_id)play(item,{kind:'series',id:catalog_id,season:episode[1],episode:episode[2]});else open(item);}}
      trailing={item.kind!=='episode'&&(isHistory?<FavoriteIndicator active={item.favorite||!!item.portal_favorite}/>:<Favorite keyboard title={item.title} active={isFavorite(item)} action={()=>favorite(item)}/>)}/>;
  };
  const renderYouTube=(row:YouTubeLibraryItem)=><Row key={'youtube:'+row.id} focusId={'youtube:'+row.id} title={row.title}
    detail={row.kind==='channel'?'YouTube · Subscription':row.channel+' · YouTube'+(row.watched?' · Watched':'')+(isHistory&&row.watched_at?' · '+new Date(row.watched_at*1000).toLocaleDateString():'')}
    leading={<RowArtwork src={imageFor(row)} kind={row.kind} />}
    open={()=>row.kind==='channel'?openChannel(row):setSelected(row)}
    trailing={row.kind === 'channel' && !isHistory ? <Favorite keyboard title={row.title} active={!!row.favorite} action={()=>void toggleYouTube(row)}/> : undefined}/>;
  const youtubeItemsForTab = isFavorites ? sortedYouTubeFavorites : youtube.items;
  return <div className="list-page"><Heading title={pageLabel(page)} browseToolbar={isFavorites ? 'results' : undefined}>
    {isFavorites && <div className="browse-actions" role="group" aria-label="Browse actions">
      <BrowseOrderControls kind="favorites" sort={favSort} pinFavorites={false} favoritesOnly hidePin iconOnly
        changeSort={sort => updateFavPrefs({ sort })} changePin={() => {}} />
    </div>}
  </Heading>
    {isSearch && <div className="library-search" data-browse-toolbar="results"><form className="global-search-form" onSubmit={e=>{e.preventDefault();submit();}}>
      <Filter label="Search all media..." value={text} change={setText} />
      {connected&&showYouTube&&<Button type="submit" disabled={!text.trim()||new TextEncoder().encode(text.trim()).length>200}>Search YouTube</Button>}
    </form></div>}
    <div className="library-tabs" data-browse-toolbar="results"><Tabs options={kinds} value={type} label={`Filter ${pageLabel(page)}`} change={value=>{setType(value);setHistoryPage({type:value,offset:0});}} /></div>
    <div data-browse-pane="library">
    {showLocal&&<>{sparseResults?<div className="rows"><VirtualCatalog
      key={JSON.stringify([page,type,query,activeSort,revisions.parental,revisions.portals])}
      index={{bounded:false,complete:true,items:[]}} titles={[]} list kind={filterKind??'movie'} api={api}
      category="" sort={activeSort} pinFavorites={false} revision={listRevision} grantId={grantId}
      scopeName={'results:'+page+':'+type+':'+activeSort} remoteQuery={query}
      windowLoader={(offset,token,signal)=>api.resultWindow(isFavorites?'favorites':'search',filterKind,query,offset,activeSort,token,signal)}
      renderItem={item=>renderLocal({item,episode:null,last_played:0})} open={open} favorite={favorite} retry={retry}/></div>:<>
      <Status result={result} retry={retry} overlay/>
      {unifiedAll&&connected&&(youtube.error||(!result.loading&&youtube.refreshing))&&<Status result={youtube} retry={()=>void youtube.fetchPage()} overlay/>}
      {unifiedAll&&actionError&&<p role="alert">{actionError}</p>}
      <div className="rows">{unifiedAll
        ?<WindowedRows items={unifiedRows} identify={entry=>entry.key} render={entry=>entry.source==='iptv'?renderLocal(entry.row):renderYouTube(entry.row)}/>
        :<WindowedRows items={rows} identify={row=>itemKey(row.item.kind, row.item.id, row.item.source)} render={renderLocal}/>}</div>
      {isHistory&&(historyOffset>0||history.value?.next_offset!=null||history.loading&&historyPage.offset>0)&&<div role="group" aria-label="History page" className="browse-actions">
        <Button disabled={history.loading||historyOffset===0} onClick={()=>setHistoryPage({type,offset:Math.max(0,historyOffset-50)})}>Previous page</Button>
        <span role="status">Page {Math.floor(historyOffset/50)+1}</span>
        <Button disabled={history.loading||history.value?.next_offset==null} onClick={()=>setHistoryPage({type,offset:history.value?.next_offset??historyOffset})}>Next page</Button>
      </div>}
      {!isHistory&&!local.done&&!local.error&&!!local.value?.length&&<Button disabled={local.loading} onClick={()=>setLocalLimit(n=>n+catalogPageSize)}>More IPTV results</Button>}
      {unifiedAll&&connected&&youtube.next&&<Button disabled={youtube.loading} onClick={()=>void youtube.fetchPage(true)}>More YouTube results</Button>}
      {unifiedAll?!unifiedRows.length&&!result.loading&&!result.error&&!(connected&&youtube.loading&&!youtube.error)&&<Empty>No matches found</Empty>
        :!rows.length&&!result.loading&&!result.error&&<Empty>{isSearch&&!query?'Enter a title to search':type==='All'?'No IPTV matches found':'No matches found'}</Empty>}
      </>}</>}
    {!unifiedAll&&showYouTube&&(connected||type==='YouTube')&&<section className={isHistory?'youtube-history youtube-list-section':'youtube-list-section'} aria-label="YouTube results">
      {type==='All'&&<h3>YouTube</h3>}
      {status.error?<Status result={status} retry={retry}/>:!connected?(!status.loading&&<Empty>Connect YouTube in Settings for this profile.</Empty>):<>
        {isSearch&&!text.trim()?<Empty>Enter a title to search YouTube.</Empty>:waitingForSubmit?<p className="muted">Select Search YouTube or press Enter to find videos.</p>:<>
          <Status result={youtube} retry={()=>void youtube.fetchPage()} overlay/>
          {actionError&&<p role="alert">{actionError}</p>}
          {isHistory&&<p className="muted">Videos marked watched in Media Hub. External YouTube history is not imported.</p>}
          <div className="rows"><WindowedRows items={youtubeItemsForTab} identify={row=>'youtube:'+row.id} render={renderYouTube}/></div>
          {!youtubeItemsForTab.length&&!youtube.loading&&!youtube.error&&<Empty>No YouTube {isFavorites?'favourites':isHistory?'watch history':'matches'} found</Empty>}
          {youtube.next&&<Button disabled={youtube.loading} onClick={()=>void youtube.fetchPage(true)}>More YouTube results</Button>}
        </>}
      </>}
    </section>}
    </div>
    {selected&&<VideoDetails key={selected.id} api={api} launch={props.launch} video={selected} close={()=>setSelected(undefined)} queueChanged={refreshYouTube}/>}
  </div>;
}

function ProfileManagement({ api, bridge, grant, profile, profiles, switchProfile, refreshProfiles, revision, parentalChanged, unlockRequested, consumeUnlock }: {
  api: ServerApi; bridge: ServerBridge; grant: SavedGrant; profile: ServerProfile; profiles: ServerProfile[];
  switchProfile: (id: number) => void; refreshProfiles: () => void;
  revision: number; parentalChanged: (unlocked: boolean) => void; unlockRequested: boolean; consumeUnlock: () => void;
}) {
  const [editing, setEditing] = useState<ServerProfile | 'new'>();
  const [adultRevision, setAdultRevision] = useState(0);
  const adult = useLoad('profile-parental', revision + adultRevision, () => api.parentalStatus());
  const [name, setName] = useState('');
  const [adultWasEnabled, setAdultWasEnabled] = useState(false);
  const [adultEnabled, setAdultEnabled] = useState(false);
  const [adultPin, setAdultPin] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const input = useRef<HTMLInputElement>(null);
  const close = () => { if (!busy) { setEditing(undefined); setAdultPin(''); setError(''); } };
  useBackLayer(!!editing, close);
  const targetApi = useCallback((id: number) => id === profile.id ? api : new ServerApi(bridge.transport(grant.id, id)), [api, bridge, grant.id, profile.id]);
  const edit = useCallback((target: ServerProfile | 'new', forceEnableAdult = false) => {
    const isUnlocked = target !== 'new' && (target.id === profile.id ? !!adult.value?.unlocked : targetApi(target.id).isAdultUnlocked());
    setName(target === 'new' ? '' : target.name);
    setAdultWasEnabled(isUnlocked);
    setAdultEnabled(isUnlocked || forceEnableAdult);
    setAdultPin('');
    setError('');
    setEditing(target);
  }, [adult.value?.unlocked, profile.id, targetApi]);
  useEffect(() => {
    if (!unlockRequested || !adult.value) return;
    if (adult.value.configured && !adult.value.unlocked) edit(profile, true);
    consumeUnlock();
  }, [unlockRequested, adult.value, consumeUnlock, edit, profile]);
  async function save() {
    if (!editing || !name.trim() || busy) return;
    if (adultEnabled && !adultWasEnabled && !/^\d{4}$/.test(adultPin)) return;
    setBusy(true);
    setError('');
    try {
      let saved = editing;
      if (saved === 'new') {
        saved = await api.createProfile(name.trim());
        setEditing(saved);
        refreshProfiles();
      } else if (name.trim() !== saved.name) {
        await api.renameProfile(saved.id, name.trim());
        saved = { ...saved, name: name.trim() };
        setEditing(saved);
        refreshProfiles();
      }
      const scopedApi = targetApi(saved.id);
      if (adultEnabled && !adultWasEnabled) {
        await scopedApi.unlockAdult(adultPin);
        setAdultRevision(n => n + 1);
        if (saved.id === profile.id) parentalChanged(true);
      } else if (!adultEnabled && adultWasEnabled) {
        await scopedApi.lockAdult();
        setAdultRevision(n => n + 1);
        if (saved.id === profile.id) parentalChanged(false);
      }
      setEditing(undefined);
      setAdultPin('');
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(false); }
  }
  return <div className="list-page"><header className="management-heading"><div><h2>Profile Management</h2><p className="muted">Manage IPTV profiles, favourites and history per profile.</p></div>
    <div className="tools"><Button primary onClick={() => edit('new')}>+ Add Profile</Button></div></header>
    <Status result={adult} retry={() => setAdultRevision(n => n + 1)} />
    <div className="rows">{profiles.map(row => {
      const active = row.id === profile.id;
      return <Row key={row.id} title={row.name}
        detail={active ? 'Active' : 'Switch profile'} open={() => { if (!busy) switchProfile(row.id); }}
        trailing={<IconButton label={'Edit ' + row.name} disabled={busy} onClick={() => edit(row)}><Edit3 /></IconButton>} />;
    })}</div>
    {editing && <Dialog title={editing === 'new' ? 'Add profile' : 'Edit profile'} close={close} initialFocus={input}>
      <form className="editor" onSubmit={event => { event.preventDefault(); void save(); }}>
        <label>Profile name<input ref={input} value={name} maxLength={128} required disabled={busy} onChange={event => setName(event.target.value)} /></label>
        <label className="editor-checkbox"><input type="checkbox" checked={adultEnabled} disabled={!adult.value?.configured || busy} onChange={event => {
          setAdultEnabled(event.target.checked);
          setAdultPin('');
          setError('');
        }} />Enable adult channels</label>
        {adult.value && !adult.value.configured && <small>Set the global parental PIN in Portal Management first.</small>}
        {adultEnabled && !adultWasEnabled && (
          <label>Parental PIN<input type="password" inputMode="numeric" autoComplete="off" maxLength={4} disabled={busy} value={adultPin}
            onChange={event => { setAdultPin(event.target.value.replace(/\D/g, '')); setError(''); }} /></label>
        )}
        {error && <p role="alert">{error}</p>}
        <footer><Button disabled={busy} onClick={close}>Cancel</Button>
          <Button primary type="submit" disabled={busy || !name.trim() || (adultEnabled && !adultWasEnabled && !/^\d{4}$/.test(adultPin))}>{busy ? 'Saving…' : 'Save'}</Button></footer>
      </form>
    </Dialog>}
  </div>;
}

function ClientPasswordSettings({ api }: { api: ServerApi }) {
  const [revision, setRevision] = useState(0);
  const status = useLoad('client-password', revision, () => api.passwordStatus());
  const [open, setOpen] = useState(false);
  const [token, setToken] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [saved, setSaved] = useState(false);
  const length = new TextEncoder().encode(password).length;
  const valid = length >= 12 && length <= 256 && password === confirm && !!token.trim();
  const close = () => {
    if (busy) return;
    setOpen(false); setToken(''); setPassword(''); setConfirm(''); setError('');
  };
  useBackLayer(open, close);
  async function save() {
    if (!valid || busy) return;
    setBusy(true); setError('');
    try {
      await api.setPassword(password, token.trim());
      setToken(''); setPassword(''); setConfirm(''); setOpen(false); setSaved(true);
      setRevision(value => value + 1);
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(false); }
  }
  return <section className="panel portal">
    <div><h3>Client password</h3><p className="muted">Shared by profiles on this connection. Client token required to set or reset.</p>
      <Status result={status} retry={() => setRevision(value => value + 1)} />
      {status.value && <small>{status.value.configured ? 'Password configured' : 'No password configured'}</small>}
      {saved && <p role="status">Password saved. Existing password sessions have been signed out.</p>}
    </div>
    {status.value && <Button onClick={() => { setSaved(false); setOpen(true); }}>{status.value.configured ? 'Reset password' : 'Set password'}</Button>}
    {open && <Dialog title={status.value?.configured ? 'Reset password' : 'Set password'} close={close}>
      <form className="editor" onSubmit={event => { event.preventDefault(); void save(); }}>
        <p className="muted">Enter your provisioned client token and choose a new password.</p>
        <label>Client token<input type="password" autoComplete="off" value={token} required disabled={busy} onChange={event => { setToken(event.target.value); setError(''); }} /></label>
        <label>New password<input type="password" autoComplete="new-password" maxLength={256} value={password} disabled={busy} onChange={event => setPassword(event.target.value)} /></label>
        <small>12–256 UTF-8 bytes</small>
        <label>Confirm password<input type="password" autoComplete="new-password" maxLength={256} value={confirm} disabled={busy} onChange={event => setConfirm(event.target.value)} /></label>
        {confirm && password !== confirm && <p role="alert">Passwords do not match.</p>}
        {error && <p role="alert">{error}</p>}
        <p className="muted">Saving signs out all existing password sessions for this connection.</p>
        <footer><Button disabled={busy} onClick={close}>Cancel</Button><Button primary type="submit" disabled={!valid || busy}>{busy ? 'Saving…' : 'Save password'}</Button></footer>
      </form>
    </Dialog>}
  </section>;
}

function ParentalSettings({api,changed,revision}: {api:ServerApi; changed:(unlocked:boolean)=>void; revision:number}) {
  const [localRevision,setLocalRevision]=useState(0);
  const status=useLoad('parental',revision+localRevision,()=>api.parentalStatus());
  const [open,setOpen]=useState(false);
  const [token,setToken]=useState('');
  const [pin,setPin]=useState('');
  const [approved,setApproved]=useState(false);
  const [confirm,setConfirm]=useState('');
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState('');
  const valid = /^\d{4}$/.test(pin) && pin===confirm && !!token.trim();
  function close(){setOpen(false);setToken('');setPin('');setConfirm('');setError('');}
  useBackLayer(open,()=>{if(!busy)close();});
  async function submit(){
    if(!open||busy||!valid)return;
    setBusy(true);setError('');
    try {
      await api.setParentalPin(pin, token.trim());
      close();setLocalRevision(n=>n+1);changed(false);
    }catch(e){setError(errorText(e));}finally{setBusy(false);}
  }
  return <section className="panel portal">
    <div><h3>Parental PIN</h3><p className="muted">One PIN for all profiles and portal connections on this server. Client token required to reset.</p>
      <Status result={status} retry={() => setLocalRevision(n => n + 1)} />
      {status.value && <small role="status">{status.value.configured ? 'PIN configured' : 'No PIN configured'}</small>}
    </div>
    {status.value && <Button disabled={busy} onClick={() => setOpen(true)}>Reset PIN</Button>}
    {open && <Dialog title="Reset PIN" close={() => { if (!busy) close(); }}>
      <form className="editor" onSubmit={event => { event.preventDefault(); void submit(); }}>
        <p className="muted">Enter your provisioned client token and choose a four-digit PIN. Saving locks adult channels for all profiles.</p>
        <label>Client token<input type="password" autoComplete="off" disabled={busy} required value={token} onChange={e => { setToken(e.target.value); setError(''); }} /></label>
        <label>New PIN<input type="password" inputMode="numeric" autoComplete="off" maxLength={4} disabled={busy} value={pin} onChange={e => setPin(e.target.value.replace(/\D/g, ''))} /></label>
        <label>Confirm PIN<input type="password" inputMode="numeric" autoComplete="off" maxLength={4} disabled={busy} value={confirm} onChange={e => setConfirm(e.target.value.replace(/\D/g, ''))} /></label>
        {confirm && confirm !== pin && <p role="alert">PINs do not match.</p>}
        {error && <p role="alert">{error}</p>}
        <footer><Button disabled={busy} onClick={close}>Cancel</Button><Button primary type="submit" disabled={busy || !valid}>{busy ? 'Saving…' : 'Save PIN'}</Button></footer>
      </form>
    </Dialog>}
  </section>;
}

const homeColorPresets = [
  ['#3b82f6', 'Electric Blue'],
  ['#60a5fa', 'Sky Blue'],
  ['#a855f7', 'Vibrant Purple'],
  ['#8b5cf6', 'Cool Violet'],
  ['#c084fc', 'Bright Orchid'],
  ['#e2e8f0', 'Monochrome Ice'],
  ['#f97316', 'Bright Orange'],
] as const;

const settingsTabs = ['Portal Management', 'Profile Management', 'Local Library', 'YouTube', 'Appearance'] as const;

const portalIdentityFields = [
  { key: 'serial', label: 'Serial number', pattern: '[A-Za-z0-9]{13}', hint: '13 letters or digits' },
  { key: 'device_id', label: 'Device ID', pattern: '[A-Fa-f0-9]{64}', hint: '64 hexadecimal characters' },
  { key: 'device_id2', label: 'Device ID 2' },
] as const;

const mag520Fields = [
  { key: 'signature', label: 'Signature' },
  { key: 'prehash', label: 'Prehash', pattern: '[A-Fa-f0-9]{40}', hint: '40 hexadecimal characters' },
  { key: 'hw_version_2', label: 'Hardware version 2' },
] as const;

const portalOverrides = [
  ['timezone', 'Timezone', 'Europe/Paris'],
  ['user_agent', 'Portal user agent', 'Device default'],
  ['hw_version', 'Hardware version', 'Device default'],
  ['image_version', 'Image version', 'Device default'],
  ['portal_version', 'Portal version', 'Device default'],
  ['media_user_agent', 'Media user agent', 'Device default'],
] as const;

function PortalEditor({ api, portalId, canDelete, close, saved }: {
  api: ServerApi; portalId?: string; canDelete?: boolean; close: () => void; saved: () => void;
}) {
  const [revision, setRevision] = useState(0);
  const details = useLoad('portal-details:' + (portalId ?? 'new'), revision, () => api.portalDetails(portalId!), !!portalId);
  const [draft, setDraft] = useState<PortalInput>({ label: '', url: '', mac: '', mag520: false, allow_http_media: false, allow_multiple_streams: true });
  const [hydrated, setHydrated] = useState(!portalId);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [confirmDelete, setConfirmDelete] = useState(false);
  useBackLayer(true, () => { if (!busy) close(); });
  useEffect(() => {
    if (!portalId || !details.value || hydrated) return;
    const d = details.value;
    setDraft({
      label: d.label, url: d.url, mac: d.mac, mag520: d.mag520, allow_http_media: !!d.allow_http_media,
      allow_multiple_streams: d.allow_multiple_streams ?? true,
      timezone: d.timezone ?? '', user_agent: d.user_agent ?? '', hw_version: d.hw_version ?? '',
      image_version: d.image_version ?? '', portal_version: d.portal_version ?? '', media_user_agent: d.media_user_agent ?? '',
    });
    setHydrated(true);
  }, [portalId, details.value, hydrated]);

  const setField = (key: keyof PortalInput, value: string | boolean) => setDraft(current => ({ ...current, [key]: value }));
  const isHttpPortal = draft.url.trim().toLowerCase().startsWith('http://');
  const configured = details.value?.configured;
  const field = (
    key: Exclude<keyof PortalInput, 'mag520' | 'allow_http_media' | 'allow_multiple_streams'>,
    label: string,
    options: { required?: boolean; pattern?: string; hint?: string; sensitive?: boolean; placeholder?: string; type?: string } = {},
  ) => {
    const savedSecret = options.sensitive && !!configured?.[key as keyof typeof configured];
    const required = options.required && !savedSecret;
    const placeholder = savedSecret ? 'Configured — leave blank to keep' : options.placeholder;
    return <label key={key}>{label}<input value={draft[key] ?? ''} required={required} disabled={busy || !hydrated}
      pattern={options.pattern} placeholder={placeholder} title={options.hint}
      type={options.sensitive ? 'password' : options.type ?? 'text'} autoComplete="off"
      onChange={event => setField(key, event.target.value)} />
      {options.hint && <small>{options.hint}</small>}</label>;
  };

  async function submit() {
    if (busy || !hydrated) return;
    const trimmedUrl = draft.url.trim();
    try {
      const parsed = new URL(trimmedUrl);
      if (!['http:', 'https:'].includes(parsed.protocol) || parsed.username || parsed.password || /[?#]/.test(trimmedUrl)) {
        setError('Enter an HTTP or HTTPS portal URL without credentials, a query, or a fragment.');
        return;
      }
    } catch {
      setError('Enter an HTTP or HTTPS portal URL without credentials, a query, or a fragment.');
      return;
    }
    if (!draft.label.trim()) { setError('Enter a portal name.'); return; }
    if (draft.mag520) {
      const missingMag = ['device_id2', 'signature', 'hw_version_2'] as const;
      if (missingMag.some(k => !draft[k]?.trim() && !configured?.[k])) {
        setError('Enter Device ID 2, Signature, and Hardware version 2.');
        return;
      }
    }
    setBusy(true);
    setError('');
    try {
      const payload: PortalInput = {
        label: draft.label.trim(), url: trimmedUrl, mac: draft.mac.trim(), mag520: draft.mag520,
        allow_http_media: trimmedUrl.toLowerCase().startsWith('http://') && !!draft.allow_http_media,
        allow_multiple_streams: draft.allow_multiple_streams ?? true,
        timezone: draft.timezone?.trim() ?? '', user_agent: draft.user_agent?.trim() ?? '',
        hw_version: draft.hw_version?.trim() ?? '', image_version: draft.image_version?.trim() ?? '',
        portal_version: draft.portal_version?.trim() ?? '', media_user_agent: draft.media_user_agent?.trim() ?? '',
      };
      for (const secretKey of ['serial', 'device_id', 'device_id2', 'signature', 'prehash', 'hw_version_2', 'adid'] as const) {
        const value = draft[secretKey]?.trim();
        if (value) payload[secretKey] = value;
      }
      if (portalId) await api.updatePortal(portalId, payload);
      else await api.createPortal(payload);
      saved();
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(false); }
  }

  async function remove() {
    if (!portalId || !canDelete || busy) return;
    setBusy(true); setError('');
    try { await api.removePortal(portalId); setConfirmDelete(false); saved(); }
    catch (e) { setError(errorText(e)); }
    finally { setBusy(false); }
  }

  return <Dialog title={confirmDelete ? 'Delete portal?' : portalId ? 'Edit portal' : 'Add portal'} className="portal-editor" close={() => { if (busy) return; if (confirmDelete) setConfirmDelete(false); else close(); }}>
    <Status result={details} retry={() => setRevision(n => n + 1)} label="portal settings" />
    {confirmDelete ? <section><p>Delete {draft.label || 'this portal'} and its saved portal settings? This cannot be undone.</p>
      {error && <p role="alert">{error}</p>}
      <footer><Button disabled={busy} onClick={() => setConfirmDelete(false)}>Cancel</Button>
        <Button primary disabled={busy} onClick={() => void remove()}>{busy ? 'Deleting…' : 'Delete portal'}</Button></footer>
    </section> : hydrated && <form className="editor" onSubmit={event => { event.preventDefault(); void submit(); }}>
      {field('label', 'Name', { required: true })}
      {field('url', 'Portal URL', { required: true, type: 'url', placeholder: 'https://portal.example/stalker_portal' })}
      {isHttpPortal && <label className="editor-checkbox"><input type="checkbox" checked={!!draft.allow_http_media} disabled={busy}
        onChange={event => setField('allow_http_media', event.target.checked)} />Allow unencrypted provider media and artwork</label>}
      <label className="editor-checkbox"><input type="checkbox" checked={draft.allow_multiple_streams ?? true} disabled={busy}
        onChange={event => setField('allow_multiple_streams', event.target.checked)} />Allow multiple simultaneous streams</label>
      <label>Device mode<select disabled={busy} value={draft.mag520 ? 'mag520' : 'generic'} onChange={event => setField('mag520', event.target.value === 'mag520')}>
        <option value="generic">Generic Stalker</option><option value="mag520">MAG520 / STBEmu</option>
      </select></label>
      {field('mac', 'MAC address', { required: true, pattern: '[A-Fa-f0-9]{2}(:[A-Fa-f0-9]{2}){5}', placeholder: '02:00:00:00:00:01' })}
      <fieldset><legend>Device identity</legend>
        {portalIdentityFields.map(entry => field(entry.key, entry.label, {
          required: !!draft.mag520, sensitive: true,
          pattern: draft.mag520 && 'pattern' in entry ? entry.pattern : undefined,
          hint: draft.mag520 && 'hint' in entry ? entry.hint : undefined,
        }))}
        {draft.mag520 && mag520Fields.map(entry => field(entry.key, entry.label, {
          required: true, sensitive: true,
          pattern: 'pattern' in entry ? entry.pattern : undefined,
          hint: 'hint' in entry ? entry.hint : undefined,
        }))}
        {draft.mag520 && field('adid', 'ADID (optional)', { sensitive: true })}
      </fieldset>
      <details><summary>Advanced request settings</summary><div className="portal-overrides">
        {portalOverrides.map(([key, label, placeholder]) => field(key, label, { placeholder }))}
      </div></details>
      {error && <p role="alert">{error}</p>}
      <footer>{portalId && canDelete && <Button disabled={busy} onClick={() => { setError(''); setConfirmDelete(true); }}>Delete portal</Button>}
        <Button disabled={busy} onClick={close}>Cancel</Button><Button primary type="submit" disabled={busy}>{busy ? 'Saving…' : 'Save'}</Button></footer>
    </form>}
  </Dialog>;
}

function PortalManagement({ api, parentalChanged, revision, parentalRevision, retry, refreshPortals }: {
  api: ServerApi;
  parentalChanged: (unlocked: boolean) => void; revision: number; parentalRevision: number; retry: () => void; refreshPortals: () => void;
}) {
  const [localRevision, setLocalRevision] = useState(0);
  const portalsResult = useLoad('portal-management', revision + localRevision, () => api.portals());
  const [menu, setMenu] = useState('');
  const [editing, setEditing] = useState<string>();
  const [deleting, setDeleting] = useState<Portal>();
  const [status, setStatus] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const items: Portal[] = portalsResult.value ?? [];
  const hasBusy = items.some(item => item.busy);
  useEffect(() => {
    if (!hasBusy) return;
    const timer = window.setTimeout(() => setLocalRevision(n => n + 1), 1000);
    return () => window.clearTimeout(timer);
  }, [hasBusy]);
  const canManage = items.some(item => item.can_manage === true);
  const reload = () => { setLocalRevision(n => n + 1); refreshPortals(); };
  useBackLayer(!!deleting, () => { if (!busy) setDeleting(undefined); });
  async function removePortal() {
    if (!deleting || busy) return;
    setBusy(true); setError(''); setStatus('');
    try { await api.removePortal(deleting.id); setDeleting(undefined); reload(); setStatus('Portal deleted'); }
    catch (e) { setError(errorText(e)); }
    finally { setBusy(false); }
  }
  return <div className="list-page">
    <header className="management-heading"><div><h2>Portal Management</h2><p className="muted">Manage IPTV portals (Stalker / Ministra).</p></div>
      <div className="tools">{canManage && <Button primary onClick={() => setEditing('new')}>+ Add Portal</Button>}</div></header>
    <Status result={portalsResult} retry={reload} />
    <div className="portal-list">
      {items.map(entry => {
        const connected = entry.connected === true;
        return <div className="panel portal" key={entry.id}>
          <div>
            <h3>{entry.label}</h3>
            {entry.url && <p className="muted">{entry.url}</p>}
            <small className={connected ? 'good' : 'muted'}>● {entry.busy ? 'Connecting…' : connected ? 'Connected' : 'Disconnected'}</small>
          </div>
          <div className="tools">
            {menu === entry.id && <Button disabled={busy || !!entry.busy} onClick={() => {
              setBusy(true); setError(''); setStatus('');
              void (connected ? api.disconnectPortal(entry.id) : api.connection(entry.id, true))
                .then(() => { setMenu(''); reload(); if (!connected) setStatus('Portal connected'); }, e => setError(errorText(e)))
                .finally(() => setBusy(false));
            }}>{connected ? 'Disconnect' : 'Connect'}</Button>}
            {canManage && <IconButton label={`Edit ${entry.label}`} disabled={busy} onClick={() => setEditing(entry.id)}><Edit3 /></IconButton>}
            {canManage && items.length > 1 && <IconButton label={`Delete ${entry.label}`} disabled={busy} onClick={() => { setMenu(''); setDeleting(entry); }}><Trash2 /></IconButton>}
            <IconButton label={`Actions for ${entry.label}`} disabled={busy} onClick={() => setMenu(menu === entry.id ? '' : entry.id)}><MoreHorizontal /></IconButton>
          </div>
        </div>;
      })}
    </div>
    {status && <p className="portal-status" role="status">{status}</p>}
    {error && <p role="alert">{error}</p>}
    <div className="portal-credentials">
      <ClientPasswordSettings api={api} />
      <ParentalSettings key="global" api={api} changed={parentalChanged} revision={parentalRevision} />
    </div>
    {editing && <PortalEditor api={api} portalId={editing === 'new' ? undefined : editing} canDelete={items.length > 1}
      close={() => setEditing(undefined)} saved={() => { setEditing(undefined); reload(); retry(); }} />}
    {deleting && <Dialog title="Delete portal?" close={() => { if (!busy) setDeleting(undefined); }}>
      <p>Delete {deleting.label} and its saved portal settings? This cannot be undone.</p>
      {error && <p role="alert">{error}</p>}
      <footer><Button disabled={busy} onClick={() => setDeleting(undefined)}>Cancel</Button>
        <Button primary disabled={busy} onClick={() => void removePortal()}>{busy ? 'Deleting…' : 'Delete portal'}</Button></footer>
    </Dialog>}
  </div>;
}

function ServerSettings({ openLibrary,api, bridge, grant, profile, profiles, switchProfile, refreshProfiles, initialTab, parentalChanged, revisions, retry, unlockRequested, consumeUnlock, homeColor, onChangeHomeColor }: {
  openLibrary:(root:LocalLibraryRoot)=>void; api: ServerApi; bridge: ServerBridge; grant: SavedGrant; portal: string; portalId: string; profile: ServerProfile; profiles: ServerProfile[]; choose: () => void;
  switchProfile: (id: number) => void; refreshProfiles: () => void; initialTab?: string;
  unlockRequested: boolean; consumeUnlock: () => void;
  parentalChanged: (unlocked: boolean) => void; revisions: Revisions; retry: () => void;
  homeColor: string; onChangeHomeColor: (color: string) => void;
}) {
  const [savedTab, setTab] = useViewState('server-settings-tab', initialTab ?? 'Portal Management');
  const capabilities = useLoad('settings-capabilities', revisions.portals+revisions.catalog, () => api.capabilities());
  const localEnabled = capabilities.value?.local_library === true;
  const availableTabs: readonly string[] = bridge.remote ? [...settingsTabs, 'Remote control'] : settingsTabs;
  const tab = availableTabs.includes(savedTab) && (savedTab !== 'Local Library' || localEnabled) ? savedTab : 'Portal Management';
  return <><Heading title="Settings" /><div className="settings-layout"><aside className="panel settings-nav" aria-label="Settings sections">{availableTabs.map(name => <Button selectOnFocus={name !== 'Local Library'} disabled={name === 'Local Library' && !localEnabled} key={name} primary={name === tab} aria-pressed={name === tab} onClick={() => { if (name !== tab && (name !== 'Local Library' || localEnabled)) setTab(name); }}>{name}</Button>)}<UpdateButton /></aside>
    <section className="panel settings-main">
      {tab === 'Profile Management' ? (
        <ProfileManagement api={api} bridge={bridge} grant={grant} profile={profile} profiles={profiles} switchProfile={switchProfile} refreshProfiles={refreshProfiles} revision={revisions.parental} parentalChanged={parentalChanged} unlockRequested={unlockRequested} consumeUnlock={consumeUnlock} />
      ) : tab === 'Portal Management' ? (
        <PortalManagement api={api} parentalChanged={parentalChanged} revision={revisions.portals} parentalRevision={revisions.parental} retry={retry} refreshPortals={refreshProfiles} />
      ) : tab === 'Local Library' && localEnabled ? <LocalLibrarySettings catalogRevision={revisions.catalog} openLibrary={openLibrary} api={api} manager={capabilities.value?.local_categories===true} manage={capabilities.value?.local_library_manage === true} /> : tab === 'Remote control' && bridge.remote ? <RemoteSettings api={api} remote={bridge.remote} grant={grant.id} profile={profile.id} /> : tab === 'YouTube' ? <><h2>YouTube</h2><YouTubeSettings api={api} bridge={bridge} grant={grant} revision={revisions.youtube} /></> : <div className="list-page">
        <header className="management-heading"><div><h2>Appearance</h2><p className="muted">Customize the Home and brand accent color in this client.</p></div>
          <div className="tools"><Button onClick={() => onChangeHomeColor(defaultHomeColor)}>Reset</Button></div></header>
        <div className="panel portal appearance-box">
          <div><h3>Home / brand color</h3><p className="muted">Applies to the Media Hub logo badge, profile avatar, and Home highlights ({homeColor}).</p></div>
          <label className="color-input-label">Custom<input type="color" aria-label="Pick custom home color" value={homeColor} onChange={event => onChangeHomeColor(event.target.value)} /></label>
        </div>
        <div className="color-presets">
          {homeColorPresets.map(([hex, label]) => (
            <Button key={hex} primary={homeColor === hex} aria-pressed={homeColor === hex} onClick={() => onChangeHomeColor(hex)}>
              <span className="color-swatch" style={{ backgroundColor: hex }} aria-hidden="true" />
              <span>{label}</span>
              <small>{hex}</small>
            </Button>
          ))}
        </div>
      </div>}</section>
  </div></>;
}

function LocalLibrarySettings({api,manage,manager,openLibrary,catalogRevision}:{catalogRevision:number;openLibrary:(root:LocalLibraryRoot)=>void;api:ServerApi;manage:boolean;manager:boolean}) {
  const [editing,setEditing]=useState<LocalLibraryRoot|null>();
  const [label,setLabel]=useState('');
  const [kind,setKind]=useState<'movie'|'series'>('movie');
  const [folder,setFolder]=useState<{handle:string;location:string}>();
  const [trail,setTrail]=useState<string[]>();
  const [offset,setOffset]=useState(0);
  const [folderRevision,setFolderRevision]=useState(0);
  const [approved,setApproved]=useState(false);
  const [confirm,setConfirm]=useState<LocalLibraryRoot>();
  const handle=trail?.at(-1);
  const page=useLoad('folders-'+handle+'-'+offset,folderRevision,()=>api.localFolders(handle,offset),!!trail);
  function browse(next?:string[]){setOffset(0);setTrail(next);}
  function up(){browse(trail?.length?trail.slice(0,-1):undefined);}
  function close(){setApproved(false);setEditing(undefined);setConfirm(undefined);browse();setFolder(undefined);}
  useBackLayer(editing!==undefined||!!confirm,()=>trail?up():close());
  function edit(root:LocalLibraryRoot|null){
    setLabel(root?.label??'');setKind(root?.kind??'movie');setEditing(root);setMessage('');
  }
  async function submit(request:()=>Promise<unknown>){
    setBusy('saving');setMessage('');
    try{await request();close();setRevision(n=>n+1);}
    catch(e){setMessage(errorText(e));}finally{setBusy('');}
  }
  const [revision,setRevision]=useState(0);const roots=useLoad('local-library-roots',revision+catalogRevision,()=>api.localLibraryRoots());
  const [busy,setBusy]=useState('');const [message,setMessage]=useState('');

  const access=useLoad('library-access',revision,()=>api.localAccess(),manager);
  const items=roots.value?.items??[];
  const active=items.some(r=>r.state==='queued'||r.state==='running'||r.state==='canceling');
  useEffect(()=>{if(!active)return;const timer=window.setInterval(()=>setRevision(n=>n+1),1000);return()=>window.clearInterval(timer);},[active]);
  async function scan(id:string){setBusy(id);setMessage('');try{const result=await api.scanLocalLibrary(id);setMessage(`Scan ${result.state} (${result.job}).`);setRevision(n=>n+1);}catch(e){setMessage(errorText(e));}finally{setBusy('');}}
  async function cancel(job:string,id:string){setBusy(id);setMessage('');try{const result=await api.cancelLocalLibraryScan(job);setMessage(`Scan ${result.state}.`);setRevision(n=>n+1);}catch(e){setMessage(errorText(e));}finally{setBusy('');}}
  return <div className="list-page local-library-panel"><header className="management-heading"><div><h2>Local Library</h2><p className="muted">Changes to categories leave your media files in place.</p></div><div className="tools"><Button disabled={busy!==''} onClick={()=>setRevision(n=>n+1)}>Refresh status</Button>{manager && <Button primary onClick={()=>edit(null)}>Add category</Button>}</div></header>
    <Status result={roots} retry={()=>setRevision(n=>n+1)} />{message&&editing===undefined&&!confirm&&<p role="status">{message}</p>}
    {manager && trail && <Dialog title={page.value?.location??'Server folders'} className="local-library-dialog" close={()=>browse()}>
      <div className="dialog-box">
        <span className="local-folder-path">{page.value?.location??'Loading folders…'}</span>
        <div className="actions"><Button onClick={up}>Up</Button><Button onClick={()=>setFolderRevision(n=>n+1)}>Refresh</Button></div>
      </div>
      <Status result={page} retry={()=>setFolderRevision(n=>n+1)}/>
      <div className="local-folder-list">
        {page.value?.items.map(d=><Button key={d.handle} onClick={()=>browse([...trail,d.handle])}>{d.name}</Button>)}
        {!page.loading&&!page.error&&!page.value?.items.length&&<p className="muted">No subfolders available here.</p>}
      </div>
      {(offset>0||page.value?.more)&&<div className="local-folder-pager">
        {offset>0?<Button onClick={()=>setOffset(offset-100)}>Previous</Button>:<span/>}
        {page.value?.more&&<Button onClick={()=>setOffset(offset+100)}>Next</Button>}
      </div>}
      <footer>
        <Button onClick={()=>browse()}>Cancel</Button>
        <Button primary disabled={!handle||!page.value?.selectable||page.loading} onClick={()=>{if(handle&&page.value){setFolder({handle,location:page.value.location});browse();}}}>Use this folder</Button>
      </footer>
    </Dialog>}
    {manager && !trail && editing!==undefined && <Dialog title={editing?'Edit category':'Add category'} className="local-library-dialog" close={close}>
      <div className="editor">
        <label>Name<input maxLength={128} value={label} placeholder="e.g. Personal Tamil" onChange={e=>setLabel(e.target.value)}/></label>
        <div>
          <span className="editor-field-label">Type</span>
          <div className="type-toggle">
            <Button primary={kind==='movie'} aria-pressed={kind==='movie'} onClick={()=>setKind('movie')}>Movie</Button>
            <Button primary={kind==='series'} aria-pressed={kind==='series'} onClick={()=>setKind('series')}>TV Show</Button>
          </div>
        </div>
        <div>
          <span className="editor-field-label">Server folder</span>
          <div className="dialog-box">
            <span className="local-folder-path">{folder?.location??editing?.location??'Choose a folder on the server'}</span>
            <Button onClick={()=>browse([])}>Browse folders</Button>
          </div>
        </div>
        {editing&&(folder||kind!==editing.kind)&&<label className="editor-checkbox"><input type="checkbox" checked={approved} onChange={e=>setApproved(e.target.checked)}/>Replace this catalog after scanning, even if the new folder is empty</label>}
        {message&&<p role="alert">{message}</p>}
      </div>
      <footer>
        <Button onClick={close}>Cancel</Button>
        <Button primary disabled={!!busy||!label.trim()||(!editing&&!folder)||!!(editing&&(folder||kind!==editing.kind)&&!approved)} onClick={()=>void submit(()=>api.saveCategory({label,kind,folder:folder?.handle,revision:editing?.revision},editing?.id))}>Save</Button>
      </footer>
    </Dialog>}
    {manager && confirm && <Dialog title={`Remove ${confirm.label}?`} className="local-library-dialog" close={close}>
      <p className="muted">This removes the category from Media Hub. Your media files on disk will not be modified or deleted.</p>
      {message&&<p role="alert">{message}</p>}
      <footer>
        <Button onClick={close}>Cancel</Button>
        <Button primary disabled={!!busy} onClick={()=>void submit(()=>api.removeCategory(confirm))}>Remove category</Button>
      </footer>
    </Dialog>}
    <div className="local-library-list">
      {items.map(root=>{const running=root.state==='queued'||root.state==='running'||root.state==='canceling';const failed=root.state==='failed'||root.state==='canceled';
        return <section className="local-library-row" key={root.id}>
          <div className="local-library-row-main">
            <div className="local-library-row-title">
              <span className={`local-library-status-dot ${root.available?'good':'warn'}`} aria-hidden="true" />
              <h3>{root.label}</h3>
            </div>
            <p className="local-library-row-meta">
              <span>{root.kind==='movie'?'Movies':'TV Shows'} · {root.available?'Available':'Offline'} · {root.count} items</span>
              <span>· {root.state}{root.examined?` · ${root.examined} examined`:''}{root.skipped?` · ${root.skipped} skipped`:''}{root.code?` · ${root.code}`:''}{root.last_success?` · ${new Date(root.last_success*1000).toLocaleString()}`:''}</span>
            </p>
            {manager&&root.location&&<span className="local-library-row-path" title={root.location}>{root.location}</span>}
          </div>
          <div className="local-library-row-actions">
            <IconButton label={root.kind==='movie'?'Open in Movies':'Open in TV Shows'} disabled={root.hidden||root.count===0} onClick={()=>openLibrary(root)}>{root.kind==='movie'?<Film />:<Tv />}</IconButton>
            {manage&&running&&root.job&&<IconButton label={root.state==='canceling'?'Canceling…':'Cancel'} disabled={busy===root.id||root.state==='canceling'} onClick={()=>void cancel(root.job!,root.id)}><X /></IconButton>}
            {manage&&!running&&<IconButton label={busy===root.id?'Starting…':failed?'Retry':'Scan'} disabled={busy===root.id||!root.available} onClick={()=>void scan(root.id)}><RefreshCw /></IconButton>}
            {manager&&<><IconButton label="Edit" disabled={running} onClick={()=>edit(root)}><Edit3 /></IconButton><IconButton label="Remove" disabled={running} onClick={()=>setConfirm(root)}><Trash2 /></IconButton></>}
          </div>
        </section>;})}
    </div>
    {!roots.loading&&!roots.error&&!items.length&&<Empty>{manager?'No local library categories yet. Select Add category to choose a server folder.':'No local library categories are configured yet. Ask the server operator to authorize a library manager.'}</Empty>}
    {manager&&!!access.value?.items.length&&<section className="local-library-access" aria-label="Client access">
      <h3>Client access</h3>
      {access.value.items.map(c=><div className="local-library-access-row" key={c.client}>
        <strong>{c.client}</strong>
        <div className="tools">{c.level===3?<span className="muted">Manager</span>:['Denied','Read','Scan'].map((text,i)=><Button key={text} disabled={!!busy} primary={c.level===i} aria-pressed={c.level===i} onClick={()=>void submit(()=>api.setLocalAccess(c.client,i))}>{text}</Button>)}</div>
      </div>)}
    </section>}
  </div>;
}

function toggleBrowserFullscreen(element: HTMLElement | null) {
  if (document.fullscreenElement) void document.exitFullscreen()?.catch(() => {});
  else void element?.requestFullscreen?.().catch(() => {});
}

function useFullscreenState() {
  const [active, setActive] = useState(() => !!document.fullscreenElement);
  useEffect(() => {
    const sync = () => setActive(!!document.fullscreenElement);
    document.addEventListener('fullscreenchange', sync);
    return () => document.removeEventListener('fullscreenchange', sync);
  }, []);
  return active;
}

function ServerVideo({ onEnded, playback, selection, title, episode, subtitle, footerTitle, goLive, live, back, onCycle, remote, remoteApproval }: {
  remote?: RemotePlaybackController; remoteApproval?: RemoteApproval;
  onEnded?: (selection: Selection) => void; playback: ServerPlayback; selection: Selection; title: string; episode?: string; subtitle?: string; footerTitle?: string;
  goLive?: () => void; back?: () => boolean; backToHome?: boolean;
  onCycle?: (direction: -1 | 1) => void;
  live?: { full: boolean; currentProgram?: string; openFullscreen: (button?: HTMLElement | null) => void; exitFullscreen: () => void; cycle: (direction: -1 | 1, preserveButton?: boolean) => void; guide: ReactNode; actions?: ReactNode };
}) {
  const ref = useRef<HTMLDivElement>(null);
  const overlayRef = useRef<HTMLDivElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  const adapter = useMemo(() => isTv ? undefined : browserPlayer(() => video.current), []);
  const browserVideo = !isTv && <video ref={video} playsInline aria-label={title + ' video'} />;
  const standaloneLive = selection.kind === 'live' && !live;
  const full = live?.full ?? true;
  const [options, setOptions] = useState(false);
  const [controlsVisible, setControlsVisible] = useState(true);
  const hideTimer = useRef<number | undefined>(undefined);
  const source = useMemo(() => playback.source(selection, remoteApproval), [playback, remoteApproval, selection.source, selection.version, selection.kind, selection.id, selection.kind === 'series' ? selection.season : '', selection.kind === 'series' ? selection.episode : '', selection.kind === 'catchup' ? selection.date : '', selection.kind === 'catchup' ? selection.program : '']);
  const player = usePlayback(selection.kind === 'live' ? 'live' : 'video', selection.id, ref, full, 0, state => {
    if (state.status === 'ended') onEnded?.(selection);
  }, source, adapter);
  const state = player?.state;
  const send = player?.send;
  const remoteOwner = useRef({});
  useEffect(() => { const owner = remoteOwner.current; return () => remote?.detach(owner); }, [remote]);
  useEffect(() => { if (remote && player && (selection.kind === 'movie' || selection.kind === 'series')) remote.observe({ owner: remoteOwner.current, selection, approval: remoteApproval, generation: player.generation, state: player.state, send: player.send }); }, [remote, player, selection, remoteApproval]);
  const [showGuide, setShowGuide] = useState(false);
  const selectionKey = JSON.stringify(selection);
  const [lastSelectionKey, setLastSelectionKey] = useState(selectionKey);
  if (lastSelectionKey !== selectionKey) {
    setLastSelectionKey(selectionKey);
    setOptions(false);
    setShowGuide(false);
    setControlsVisible(true);
  }
  const playButton = useRef<HTMLButtonElement>(null);
  const settingsButton = useRef<HTMLButtonElement>(null);
  const browserFullscreen = useFullscreenState();
  const play = !!(state?.playWhenReady && state.status !== 'error' && state.status !== 'ended');
  const failed = !state || state.status === 'error';
  const seekableMode = selection.kind !== 'live';

  useEffect(() => {
    if (live && state && ['playing', 'paused', 'ended', 'error'].includes(state.status)) setShowGuide(true);
  }, [!!live, state?.status]);

  function scheduleHide() {
    window.clearTimeout(hideTimer.current);
    if (!full || !play || options || failed) return;
    hideTimer.current = window.setTimeout(() => setControlsVisible(false), 3000);
  }
  function wakeControls() {
    setControlsVisible(true);
    scheduleHide();
  }
  useEffect(() => {
    if (!full || !play || options || failed) {
      window.clearTimeout(hideTimer.current);
      setControlsVisible(true);
      return;
    }
    scheduleHide();
    return () => window.clearTimeout(hideTimer.current);
  }, [full, play, options, failed]);

  useLayoutEffect(() => {
    if ((!live || live.full) && !options) playButton.current?.focus({ preventScroll: true });
  }, [!!live, live?.full, selectionKey]);

  const cycleHandler = onCycle ?? live?.cycle;
  useEffect(() => {
    if (!isTv) return;
    function handleRemoteKey(event: KeyboardEvent) {
      if (event.defaultPrevented || event.repeat || event.altKey || event.ctrlKey || event.metaKey ||
          document.querySelector('dialog[open]') || overlayRef.current?.closest('[inert]')) return;
      const active = document.activeElement;
      if (active instanceof HTMLElement && active.matches('input:not([type=range]), textarea, select, [contenteditable=true]')) return;
      // A preview accepts transport keys only while its channel/preview pane owns focus.
      if (live && !live.full && !active?.closest('[data-browse-pane="channels"], [data-browse-pane="preview"]')) return;
      switch (event.key) {
        case 'MediaPlayPause': if (!failed) send?.({ type: play ? 'pause' : 'play' }); break;
        case 'MediaPlay': if (!failed) send?.({ type: 'play' }); break;
        case 'MediaPause': if (!failed) send?.({ type: 'pause' }); break;
        case 'MediaRewind':
        case 'MediaFastForward':
          if (seekableMode && state?.seekable) send?.({ type: 'seekBy', value: event.key === 'MediaRewind' ? -10000 : 10000 });
          break;
        case 'MediaTrackPrevious':
        case 'MediaTrackNext':
          if (cycleHandler) cycleHandler(event.key === 'MediaTrackPrevious' ? -1 : 1);
          break;
        case 'ColorF0Red': {
          if (!live || live.full || active?.closest('[data-focus-id]')?.getAttribute('data-focus-id') !== 'live:' + selection.id) return;
          const record = overlayRef.current?.parentElement?.querySelector<HTMLButtonElement>('.live-channel-actions button[data-tv-color="red"]');
          if (!record || record.disabled || record.getAttribute('aria-disabled') === 'true') return;
          record.click();
          break;
        }
        case 'ColorF3Blue': if (!full) return; break; // reveal title/current programme and playback information
        default: return;
      }
      event.preventDefault();
      wakeControls();
    }
    window.addEventListener('keydown', handleRemoteKey);
    return () => window.removeEventListener('keydown', handleRemoteKey);
  });

  function handleBack() {
    if (document.fullscreenElement) void document.exitFullscreen()?.catch(() => {});
    if (back) back();
    else live?.exitFullscreen();
  }
  // Route-backed playback lets the main Back handler traverse history.
  useBackLayer(options || (!!live?.full && !back), () => {
    if (options) {
      setOptions(false);
      settingsButton.current?.focus({ preventScroll: true });
    } else if (live?.full) {
      handleBack();
    }
  });

  const retryButton = <Button onClick={() => send?.({ type: 'retry' })}>Retry</Button>;
  const status = failed ? <div className="tv-status" role="alert">{state?.error ?? 'Playback unavailable'} {(!live || full) && retryButton}</div>
    : <PlaybackProgress state={state} />;

  const positionMs = state?.positionMs ?? 0;
  const durationMs = state?.durationMs ?? 0;
  const progress = durationMs > 0 ? Math.max(0, Math.min((positionMs / durationMs) * 100, 100)) : 0;
  const speed = state?.rate ?? 1;

  useEffect(() => {
    if (!live?.full || options) return;
    function switchChannel(event: KeyboardEvent) {
      if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ||
          document.querySelector('dialog[open]') || overlayRef.current?.closest('[inert]')) return;
      const active = document.activeElement;
      if (active !== document.body && !overlayRef.current?.contains(active)) return;
      event.preventDefault();
      wakeControls();
      if (!event.repeat) live?.cycle(event.key === 'ArrowUp' ? -1 : 1);
    }
    window.addEventListener('keydown', switchChannel, true);
    return () => window.removeEventListener('keydown', switchChannel, true);
  });

  const overlayChrome = <div className={`overlay-chrome ${controlsVisible ? '' : 'is-hidden'}`}
    onPointerMove={wakeControls} onPointerDown={wakeControls} onKeyDown={wakeControls} onFocus={wakeControls}>
    <header className="overlay-header">
      <div>
        <h1><IconButton label="Back" tabIndex={-1} onClick={handleBack}><ChevronLeft /></IconButton>{title}{episode && episode.trim() !== title.trim() && <span>{episode}</span>}</h1>
        {live ? <div className="overlay-subtitle"><p className="muted">{live.currentProgram ?? 'Now playing · Live programming'}</p></div>
          : subtitle && <div className="overlay-subtitle"><small className="accent">{subtitle}</small></div>}
      </div>
      {(live || standaloneLive) ? <span className="live-badge">LIVE</span> : selection.kind === 'catchup' && goLive ? <Button onClick={() => {
        if (document.fullscreenElement) void document.exitFullscreen()?.catch(() => {});
        goLive();
      }}>Go live</Button> : null}
    </header>
    <footer className="overlay-footer">
      {selection.kind === 'catchup' && footerTitle && <h2>{footerTitle}</h2>}
      {seekableMode && <input className="seek" type="range" aria-label="Playback position" min={0} max={durationMs || 1} step="any"
        value={positionMs} disabled={!state?.seekable}
        style={{ background: `linear-gradient(to right, var(--accent) ${progress}%, var(--line) 0)` }}
        onKeyDown={event => { if (['ArrowLeft', 'ArrowRight'].includes(event.key)) { event.preventDefault(); send?.({ type: 'seekBy', value: event.key === 'ArrowLeft' ? -5000 : 5000 }); } }}
        onChange={event => send?.({ type: 'seekTo', value: Number(event.target.value) })} />}
      {options && state && <div className="player-options" role="group" aria-label="Playback options">
        {state.canUseAndroidCompatibility && <Button onClick={() => {
          setOptions(false);
          send?.({ type: 'useAndroidCompatibility' });
        }}>Use compatibility playback</Button>}
        <label>Audio<select aria-label="Audio track" value={state.audio.find(track => track.selected)?.id ?? ''}
          onChange={event => send?.({ type: 'selectAudioTrack', id: event.target.value || null })}>
          <option value="">Auto</option>{state.audio.map(track => <option key={track.id} value={track.id}>{track.label}</option>)}
        </select></label>
        <label>Subtitles<select aria-label="Subtitle track" value={state.subtitles.find(track => track.selected)?.id ?? ''}
          onChange={event => send?.({ type: 'selectSubtitleTrack', id: event.target.value || null })}>
          <option value="">Off</option>{state.subtitles.map(track => <option key={track.id} value={track.id}>{track.label}</option>)}
        </select></label>
        {seekableMode && <label>Speed<select aria-label="Playback speed" value={speed}
          onChange={event => send?.({ type: 'setRate', value: Number(event.target.value) })}>
          <option value={0.5}>0.5×</option><option value={1}>1×</option><option value={1.5}>1.5×</option><option value={2}>2×</option>
        </select></label>}
      </div>}
      <div className="playback-controls" data-focus-zone>
        {onCycle && <IconButton label="Previous episode" data-focus-id="cycle-episode:-1" onClick={() => onCycle(-1)}><SkipBack /></IconButton>}
        {live && <IconButton label="Previous channel" data-focus-id="cycle-channel:-1" onClick={() => live.cycle(-1, true)}><SkipBack /></IconButton>}
        <IconButton ref={playButton} data-focus-id="play-pause" label={live || standaloneLive ? (play ? 'Pause live TV' : 'Play live TV') : (play ? 'Pause' : 'Play')}
          onClick={() => send?.({ type: play ? 'pause' : 'play' })}>{play ? <Pause /> : <Play />}</IconButton>
        {onCycle && <IconButton label="Next episode" data-focus-id="cycle-episode:1" onClick={() => onCycle(1)}><SkipForward /></IconButton>}
        {live && <IconButton label="Next channel" data-focus-id="cycle-channel:1" onClick={() => live.cycle(1, true)}><SkipForward /></IconButton>}
        {seekableMode && <>
          <Button aria-label="Back 10 seconds" disabled={!state?.seekable} onClick={() => send?.({ type: 'seekBy', value: -10000 })}><RotateCcw />10</Button>
          <Button aria-label="Forward 10 seconds" disabled={!state?.seekable} onClick={() => send?.({ type: 'seekBy', value: 10000 })}><RotateCw />10</Button>
        </>}
        <span className="playback-time">{seekableMode ? `${clock(positionMs / 1000)} / ${clock(durationMs / 1000)}` : ''}</span>
        <IconButton label={state?.muted ? 'Unmute' : 'Mute'} onClick={() => send?.({ type: 'setMute', value: !state?.muted })}>{state?.muted ? <VolumeX /> : <Volume2 />}</IconButton>
        <IconButton ref={settingsButton} label="Playback settings" aria-expanded={options} onClick={() => setOptions(value => !value)}><Settings /></IconButton>
        {isTv && live?.actions}
        {!isTv && <IconButton label={browserFullscreen ? 'Exit fullscreen' : 'Fullscreen'} onClick={() => toggleBrowserFullscreen(overlayRef.current)}>
          {browserFullscreen ? <Minimize /> : <Maximize />}
        </IconButton>}
      </div>
    </footer>
  </div>;

  if (live) {
    return <>
      <div ref={overlayRef} data-tv-color-scope className={live.full ? 'live-video tv-fullscreen player-overlay' : 'live-video-frame'}>
        <div ref={ref} className={live.full ? 'video-surface native-video' : 'live-video native-video'}>
          {browserVideo}
          {!live.full && <span className="live-badge">LIVE</span>}
          {status}
        </div>
        {live.full && overlayChrome}
      </div>
      {!live.full && <>
        <div className="live-title">
          <h2>{title}</h2>
          <div className="live-channel-actions" data-tv-color-scope>
            <IconButton className="detail-icon-action" label="Play channel" onClick={event => live.openFullscreen(event.currentTarget)}><Play fill="currentColor" /></IconButton>
            {failed && retryButton}
            {live.actions}
          </div>
        </div>
        {showGuide && live.guide}
      </>}
    </>;
  }

  return <div ref={overlayRef}
    className={standaloneLive ? 'live-video tv-fullscreen player-overlay' : 'player player-overlay video'}>
    <div ref={ref} className="video-surface native-video">{browserVideo}{status}</div>
    {overlayChrome}
  </div>;
}
