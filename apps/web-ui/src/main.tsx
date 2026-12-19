import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, Clapperboard, Clock, Film, Heart, House, Menu, Play, Search, Settings, Tv, Users, X } from 'lucide-react';
import { createRoot } from 'react-dom/client';
import { ServerApp } from './server-app';
import { BrowserServer } from './browser-server';
import { nativeServer } from './server-bridge';
import { getMedia, recentChannels, type Media } from './catalog';
import { Browse, Details, Home, LibraryList } from './library';
import { isDirectionalSelection, captureFocus, discardViewsAfter, restoreFocus, useBackLayer, useDirectionalFocus, ViewEntry } from './navigation';
import { isTv } from './platform';
import { Catchup, Live, Player } from './playback';
import { SessionContext, useSession, type Modal } from './session';
import { Downloads, ManageCategories, ModalView, SettingsPage } from './settings';
import { toggle, useStore, type Profile } from './store';
import { Button, DownloadGlyph, IconButton, MaterialIcon, SidebarBrand } from './ui';
import { Pair, YouTube } from './youtube';
import './styles.css';
import './tv.css';
import './tv-remote-keys';

const links = [
  ['home', 'Home', House], ['live', 'Live TV', Tv], ['movies', 'Movies', Film],
  ['series', 'TV Series', Clapperboard], ['youtube', 'YouTube', Play], ['search', 'Search', Search],
  ['favorites', 'Favourites', Heart], ['history', 'Watch History', Clock], ['downloads', 'Downloads', House],
  ['settings', 'Settings', Settings],
] as const;

function pathFromHash() {
  return window.location.hash.slice(1).split('/').filter(Boolean).map(segment => {
    try { return decodeURIComponent(segment); } catch { return segment; }
  });
}

function Sidebar({ page, libraryOpen, setLibraryOpen }: { page: string; libraryOpen: boolean; setLibraryOpen: (open: boolean) => void }) {
  const { state, profile, setState, go } = useSession();
  const [expanded, setExpanded] = useState(false);
  const [mobile, setMobile] = useState(false);
  const profileButton = useRef<HTMLButtonElement>(null);
  useBackLayer(expanded || mobile, () => {
    setExpanded(false);
    setMobile(false);
    profileButton.current?.focus();
  });
  useEffect(() => { setMobile(false); setExpanded(false); }, [page]);
  const compact = ['home', 'live', 'catchup'].includes(page);
  const active = ({ catchup: 'live', pair: 'youtube', profiles: 'settings', portals: 'settings', categories: 'settings' } as Record<string, string>)[page] ?? page;
  const mobileTitle = ({
    home: 'Home', live: 'Live TV', catchup: 'Live TV / Catch-up', movies: 'Movies', series: 'TV Shows',
    youtube: 'YouTube', pair: 'Connect YouTube', search: 'Search', favorites: 'Favourites', history: 'Watch History',
    downloads: 'Downloads', settings: 'Settings', profiles: 'Profiles', portals: 'Portals', categories: 'Categories',
  } as Record<string, string>)[page] ?? 'Home';
  const mobileTitleFallback = mobileTitle === 'Live TV / Catch-up' ? 'Catch-up' : undefined;
  const visit = (path: string) => { setMobile(false); setExpanded(false); go(path); };
  return <aside className={`sidebar ${mobile ? 'mobile-open' : ''}`}>
    <SidebarBrand mobileTitle={mobileTitle} mobileTitleFallback={mobileTitleFallback}>
      <IconButton label={mobile ? 'Close navigation' : 'Open navigation'} className="mobile-menu" aria-expanded={mobile} onClick={() => setMobile(!mobile)}>{mobile ? <X /> : <Menu />}</IconButton>
    </SidebarBrand>
    <div className="sidebar-body"><div className="profile-control">
      <Button ref={profileButton} aria-expanded={expanded} onClick={() => setExpanded(!expanded)}><span className="avatar"><MaterialIcon name="person" /></span><strong>{profile.name}</strong><ChevronDown /></Button>
      {expanded && <div className="profile-popover panel">{state.profiles.map((entry, index) => <Button key={index} primary={state.active === index} onClick={() => { setState(current => ({ ...current, active: index })); setExpanded(false); }}>{entry.name}</Button>)}
        <Button onClick={() => visit('settings/Profile Management')}><Users />Manage profiles</Button></div>}
    </div><nav aria-label="Main navigation">{links.filter(([id]) => !compact || !['search', 'favorites', 'history'].includes(id)).map(([id, label, Icon]) =>
      <a data-navigation="select-on-focus" key={id} href={`#${id}`} aria-current={active === id ? 'page' : undefined} onClick={event => { event.preventDefault(); visit(id); }}>{id === 'downloads' ? <DownloadGlyph /> : <Icon />}<span>{label}</span></a>)}
      {compact && <details className="library-nav" open={libraryOpen} onToggle={event => setLibraryOpen(event.currentTarget.open)}><summary>Library</summary>{links.filter(([id]) => ['search', 'favorites', 'history'].includes(id)).map(([id, label, Icon]) =>
        <a data-navigation="select-on-focus" key={id} href={`#${id}`} onClick={event => { event.preventDefault(); visit(id); }}><Icon />{label}</a>)}</details>}
    </nav><div className="connection"><MaterialIcon name="circle" className={`status-dot ${state.portal >= 0 ? 'good' : 'muted'}`} />{state.portal >= 0 ? 'Portal connected' : 'Portal disconnected'}</div></div>
  </aside>;
}

function App() {
  const [state, setState] = useStore();
  const [route, setRoute] = useState(() => {
    const startup = links.find(([, label]) => label === state.settings['Startup screen'])?.[0];
    return pathFromHash().length ? pathFromHash() : [startup ?? 'home'];
  });
  const [modal, setModal] = useState<Modal | null>(null);
  const [notice, setNotice] = useState('');
  const [libraryOpen, setLibraryOpen] = useState(false);
  const page = route[0] ?? 'home';
  const profile = state.profiles[state.active] ?? state.profiles[0];
  const [entry, setEntry] = useState(0);
  const activeEntry = useRef(0);
  const snapshots = useRef(new Map<number, ReturnType<typeof captureFocus>>());
  const autoSibling = useRef(false);
  const preserveSidebar = useRef(false);
  useEffect(() => {
    const leaveSidebar = (event: FocusEvent) => {
      if (!(event.target instanceof HTMLElement) || !event.target.closest('.sidebar nav')) autoSibling.current = false;
    };
    document.addEventListener('focusin', leaveSidebar);
    return () => document.removeEventListener('focusin', leaveSidebar);
  }, []);
  const go = useCallback((path: string, replace = false) => {
    const segments = path.split('/');
    const hash = segments.map(encodeURIComponent).join('/');
    if (window.location.hash.slice(1) === hash) return;
    const automatic = isDirectionalSelection() && !!document.activeElement?.closest('.sidebar nav');
    const coalesce = automatic && autoSibling.current;
    autoSibling.current = automatic;
    preserveSidebar.current = automatic;
    if (replace || coalesce || (pathFromHash()[0] === 'live' && segments[0] === 'live' && segments.length > 1)) {
      history.replaceState({ entry: activeEntry.current }, '', '#' + hash);
      setRoute(segments);
      return;
    }
    snapshots.current.set(activeEntry.current, captureFocus());
    discardViewsAfter(activeEntry.current);
    for (const id of snapshots.current.keys()) if (id > activeEntry.current) snapshots.current.delete(id);
    const next = ++activeEntry.current;
    history.pushState({ entry: next }, '', '#' + hash);
    setModal(null);
    setEntry(next);
    setRoute(segments);
  }, []);
  const back = useCallback(() => {
    if (activeEntry.current <= 0) return false;
    history.back();
    return true;
  }, []);

  useDirectionalFocus();
  useLayoutEffect(() => {
    history.scrollRestoration = 'manual';
    history.replaceState({ entry: 0 }, '', window.location.href);
    if (isTv) document.documentElement.classList.add('tv');
    function read() {
      const next = history.state?.entry;
      autoSibling.current = false; preserveSidebar.current = false;
      if (typeof next === 'number' && next === activeEntry.current) return;
      snapshots.current.set(activeEntry.current, captureFocus());
      activeEntry.current = typeof next === 'number' ? next : activeEntry.current + 1;
      if (typeof next !== 'number') history.replaceState({ entry: activeEntry.current }, '', window.location.href);
      setEntry(activeEntry.current);
      setRoute(pathFromHash());
      setModal(null);
    }
    window.addEventListener('popstate', read);
    window.addEventListener('hashchange', read);
    return () => {
      window.removeEventListener('popstate', read);
      window.removeEventListener('hashchange', read);
    };
  }, []);
  useLayoutEffect(() => { if (!preserveSidebar.current) restoreFocus(snapshots.current.get(entry)); }, [entry]);

  useLayoutEffect(() => {
    function handleBack() {
      const dialog = document.querySelector('dialog[open]');
      if (dialog) {
        dialog.dispatchEvent(new Event('cancel', { cancelable: true }));
        return true;
      }
      if (!window.dispatchEvent(new Event('media-hub-dismiss', { cancelable: true }))) return true;
      if (back()) return true;
      if (page !== 'home') {
        const replaceRoute = (path: string) => go(path, true);
        if (page === 'video') replaceRoute(`${getMedia(route[1]).kind === 'Movies' ? 'movies' : 'series'}/${route[1]}`);
        else if (page === 'catch-player') replaceRoute(`catchup/${route[1]}`);
        else if (page === 'youtube-player' || page === 'pair') replaceRoute('youtube');
        else if (page === 'catchup') replaceRoute(`live/${route[1]}`);
        else if (page === 'profiles' || page === 'portals') replaceRoute('settings');
        else if (route.length > 1) replaceRoute(page);
        else replaceRoute('home');
        return true;
      }
      return false;
    }
    function onKey(event: KeyboardEvent) {
      if (event.key === 'Escape' && !event.defaultPrevented && !document.fullscreenElement) {
        if (!event.repeat && handleBack()) event.preventDefault();
      }
      if (!event.ctrlKey && !event.metaKey && event.key === '/' && !(event.target instanceof HTMLInputElement)) {
        event.preventDefault();
        go('search');
      }
    }
    if (isTv) window.mediaHubBack = handleBack;
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      if (isTv) delete window.mediaHubBack;
    };
  }, [back, go, page, route]);
  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(''), 2300);
    return () => window.clearTimeout(timer);
  }, [notice]);
  useEffect(() => {
    const timer = window.setInterval(() => {
      setState(current => {
        if (!current.downloads.some(entry => entry.status === 'Downloading' || entry.status === 'Queued')) return current;
        const busy = current.downloads.some(entry => entry.status === 'Downloading');
        const next = busy ? undefined : current.downloads.find(entry => entry.status === 'Queued')?.id;
        return { ...current, downloads: current.downloads.map(entry => {
          if (entry.id === next) return { ...entry, status: 'Downloading', size: 'Starting transfer…' };
          if (entry.status !== 'Downloading') return entry;
          const percent = Math.min(entry.percent + 5, 100);
          return { ...entry, percent, status: percent === 100 ? 'Completed' : 'Downloading', size: percent === 100 ? 'Available on server' : `${percent}% transferred` };
        }) };
      });
    }, 8000);
    return () => window.clearInterval(timer);
  }, [setState]);

  function updateProfile(change: (value: Profile) => Profile) {
    setState(current => ({ ...current, profiles: current.profiles.map((entry, index) => index === current.active ? change(entry) : entry) }));
  }
  function favorite(id: string) {
    updateProfile(current => ({ ...current, favorites: toggle(current.favorites, id) }));
  }
  function visible(item: Media) {
    return item.kind === 'YouTube' ? state.google : !profile.excluded[item.kind].includes(item.category);
  }
  function open(item: Media) {
    if (item.kind === 'Live TV' && item.category !== 'Adult') {
      updateProfile(current => ({
        ...current,
        recentChannels: [item.id, ...(current.recentChannels ?? (current.name === 'Personal' ? recentChannels : [])).filter(id => id !== item.id)].slice(0, 12),
      }));
    }
    go(`${({ Movies: 'movies', 'TV Series': 'series', 'Live TV': 'live', YouTube: 'youtube-player' })[item.kind]}/${item.id}`);
  }
  function start(item: Media, episode?: string) {
    if (item.kind === 'Live TV' || item.kind === 'YouTube') { open(item); return; }
    const episodeLabel = episode ?? (item.id === 'stranger' ? 'S3 E2 · The Mall Rats' : undefined);
    go(`video/${item.id}${episodeLabel ? '/' + episodeLabel : ''}`);
  }
  function download(item: Media, id = item.id, detail = `${item.kind === 'Movies' ? 'Movie' : 'Series'} · ${item.meta}`) {
    setState(current => {
      const existing = current.downloads.find(entry => entry.id === id);
      if (existing && existing.status !== 'Completed' && existing.status !== 'Failed') return current;
      const entry = { id, mediaId: item.id, detail, status: 'Queued' as const, percent: 0, size: 'Waiting' };
      return { ...current, downloads: existing ? current.downloads.map(row => row.id === id ? entry : row) : [...current.downloads, entry] };
    });
    setNotice(`${item.title} · Open Downloads to view transfer`);
  }

  let content;
  switch (page) {
    case 'home': content = <Home />; break;
    case 'live': content = <Live />; break;
    case 'catchup': content = <Catchup />; break;
    case 'movies': case 'series': content = route[1] ? <Details key={route[1]} item={getMedia(route[1])} /> : <Browse key={page} section={page === 'movies' ? 'Movies' : 'TV Series'} />; break;
    case 'search': case 'favorites': case 'history': content = <LibraryList key={route.join('/')} mode={page === 'search' ? 'Search' : page === 'favorites' ? 'Favourites' : 'Watch History'} />; break;
    case 'categories': content = <ManageCategories />; break;
    case 'profiles': case 'portals': case 'settings': content = <SettingsPage />; break;
    case 'downloads': content = <Downloads />; break;
    case 'youtube': content = <YouTube />; break;
    case 'pair': content = <Pair />; break;
    case 'video': case 'catch-player': case 'youtube-player': content = <Player key={route.join('/')} mode={page} />; break;
    default: content = <Home />;
  }
  const player = ['video', 'catch-player', 'youtube-player'].includes(page);
  return <SessionContext.Provider value={{ route, go, back, state, setState, profile, updateProfile, favorite, visible, open, start, download, setModal }}>
    <ViewEntry.Provider value={entry}>{player ? content : <div className={`shell page-${page}`}><Sidebar page={page} libraryOpen={libraryOpen} setLibraryOpen={setLibraryOpen} /><main id="content"><div className="route-view" key={entry}>{content}</div></main></div>}</ViewEntry.Provider>
    {modal && <ModalView key={JSON.stringify(modal)} modal={modal} />}
    {notice && <div className="toast" role="status">{notice}<Button onClick={() => { setNotice(''); go('downloads'); }}>Downloads</Button></div>}
  </SessionContext.Provider>;
}
const server = nativeServer ?? (import.meta.env.MODE === 'browser' ? new BrowserServer() : undefined);
createRoot(document.getElementById('root')!).render(server ? <ServerApp bridge={server} /> : <App />);
