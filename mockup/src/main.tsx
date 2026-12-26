import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, Clapperboard, Clock, Film, Heart, History, House, Menu, Play, Search, Settings, Tv, User, Users, X } from 'lucide-react';
import { createRoot } from 'react-dom/client';
import { getMedia, recentChannels, type Media } from './catalog';
import { Browse, Details, Home, LibraryList } from './library';
import { isDirectionalSelection, useDirectionalFocus } from './navigation';
import { Catchup, Live, Player } from './playback';
import { SessionContext, useSession, type Modal } from './session';
import { Downloads, ManageCategories, ModalView, SettingsPage } from './settings';
import { toggle, useStore, type Profile } from './store';
import { Button, DownloadGlyph, IconButton, MaterialIcon, SidebarBrand } from './ui';
import { Pair, YouTube } from './youtube';
import { version } from '../package.json';
import './styles.css';

if (new URLSearchParams(window.location.search).get('layout') === 'tv') document.documentElement.classList.add('tv');

const links = [
  ['home', 'Home', House], ['live', 'Live TV', Tv], ['catchup', 'Catch-up', History], ['movies', 'Movies', Film],
  ['series', 'TV Shows', Clapperboard], ['youtube', 'YouTube', Play], ['search', 'Search', Search],
  ['favorites', 'Favourites', Heart], ['history', 'Watch History', Clock], ['downloads', 'Downloads', House],
  ['settings', 'Settings', Settings],
] as const;

function pathFromHash() {
  return window.location.hash.slice(1).split('/').filter(Boolean).map(segment => {
    try { return decodeURIComponent(segment); } catch { return segment; }
  });
}

function Sidebar({ active, routeKey }: { active: string; routeKey: string }) {
  const { state, profile, setState, go } = useSession();
  const [expanded, setExpanded] = useState(false);
  const [mobile, setMobile] = useState(false);
  useEffect(() => { setMobile(false); setExpanded(false); }, [routeKey]);
  const profileButton = useRef<HTMLButtonElement>(null);
  const profileMenu = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    if (!expanded) return;
    const trigger = profileButton.current!;
    const menu = profileMenu.current!;
    function position() {
      const bounds = trigger.getBoundingClientRect();
      menu.style.left = `${bounds.left}px`;
      menu.style.top = `${bounds.bottom}px`;
      menu.style.width = `${bounds.width}px`;
      menu.style.maxHeight = `${window.innerHeight - bounds.bottom - 8}px`;
    }
    position();
    menu.showModal();
    window.addEventListener('resize', position);
    return () => {
      window.removeEventListener('resize', position);
      menu.close();
      trigger.focus({ preventScroll: true });
    };
  }, [expanded]);
  const mobileTitle = ({
    home: 'Home', live: 'Live TV', catchup: 'Live TV / Catch-up', movies: 'Movies', series: 'TV Shows',
    youtube: 'YouTube', pair: 'Connect YouTube', search: 'Search', favorites: 'Favourites', history: 'Watch History',
    downloads: 'Downloads', settings: 'Settings', profiles: 'Settings', portals: 'Settings', categories: 'Settings',
  } as Record<string, string>)[active] ?? 'Home';
  const mobileTitleFallback = mobileTitle === 'Live TV / Catch-up' ? 'Catch-up' : undefined;
  const visit = (path: string) => { setMobile(false); setExpanded(false); go(path); };
  return <aside data-feature="home" className={`sidebar ${mobile ? 'mobile-open' : ''}`}>
    <SidebarBrand mobileTitle={mobileTitle} mobileTitleFallback={mobileTitleFallback}>
      <IconButton label={mobile ? 'Close navigation' : 'Open navigation'} className="mobile-menu" aria-expanded={mobile} onClick={() => setMobile(!mobile)}>{mobile ? <X /> : <Menu />}</IconButton>
    </SidebarBrand>
    <div className="sidebar-body"><div className="profile-control">
      <Button ref={profileButton} aria-haspopup="dialog" aria-expanded={expanded} onClick={() => setExpanded(true)}><span className="avatar" aria-hidden="true"><User /></span><strong>{profile.name}</strong><ChevronDown /></Button>
      {expanded && <dialog ref={profileMenu} className="profile-popover panel" aria-label="Profile menu"
        onCancel={event => { event.preventDefault(); setExpanded(false); }}
        onClick={event => { if (event.target === event.currentTarget) setExpanded(false); }}
        onKeyDown={event => {
          if (event.key !== 'Tab') return;
          const buttons = event.currentTarget.querySelectorAll('button');
          const first = buttons[0];
          const last = buttons[buttons.length - 1];
          if (document.activeElement !== (event.shiftKey ? first : last)) return;
          event.preventDefault();
          (event.shiftKey ? last : first).focus();
        }}>{state.profiles.map((entry, index) => <Button key={index} primary={state.active === index} onClick={() => { setState(current => ({ ...current, active: index, profiles: current.profiles.map(entry => ({ ...entry, adultUnlocked: false })) })); setExpanded(false); }}>{entry.name}</Button>)}
        <Button onClick={() => visit('settings/Profile Management')}><Users />Manage profiles</Button></dialog>}
    </div><nav aria-label="Main navigation">{links.map(([id, label, Icon]) =>
      <a key={id} data-navigation="select-on-focus" data-nav-child={id === 'catchup' ? 'live' : undefined} data-feature={id === 'catchup' ? 'live' : id} href={`#${id}`} aria-current={active === id ? 'page' : undefined} onClick={event => { event.preventDefault(); visit(id); }}>{id === 'downloads' ? <DownloadGlyph /> : <Icon />}<span>{label}</span></a>)}
    </nav><div className="connection"><MaterialIcon name="circle" className={`status-dot ${state.portal >= 0 ? 'good' : 'muted'}`} /><div className="connection-label"><div>{state.portal >= 0 ? 'Server connected' : 'Server offline'}</div>{state.portal >= 0 && <small className="server-version">v{version}</small>}</div></div></div>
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
  const homeColor = state.homeColor ?? '#3b82f6';
  useLayoutEffect(() => {
    document.documentElement.style.setProperty('--home-accent', homeColor);
  }, [homeColor]);
  const page = route[0] ?? 'home';
  const previousPage = useRef(page);
  const profile = state.profiles[state.active] ?? state.profiles[0];
  const siblingRun = useRef(false);
  useEffect(() => {
    const leaveSidebar = (event: FocusEvent) => {
      if (!(event.target instanceof HTMLElement) || !event.target.closest('.sidebar nav')) siblingRun.current = false;
    };
    document.addEventListener('focusin', leaveSidebar);
    return () => document.removeEventListener('focusin', leaveSidebar);
  }, []);
  const go = useCallback((path: string, replace = false) => {
    const segments = path.split('/');
    const hash = segments.map(encodeURIComponent).join('/');
    if (window.location.hash.slice(1) === hash) return;
    const automatic = isDirectionalSelection();
    const sidebar = automatic && !!document.activeElement?.closest('.sidebar nav');
    const coalesce = sidebar && siblingRun.current;
    siblingRun.current = sidebar;
    if (replace || coalesce || (automatic && !sidebar)) history.replaceState(null, '', '#' + hash);
    else history.pushState(null, '', '#' + hash);
    setRoute(segments);
    setModal(null);
  }, []);
  useDirectionalFocus();

  useEffect(() => {
    const read = () => { siblingRun.current = false; setRoute(pathFromHash()); setModal(null); };
    window.addEventListener('hashchange', read);
    window.addEventListener('popstate', read);
    return () => { window.removeEventListener('hashchange', read); window.removeEventListener('popstate', read); };
  }, []);
  useEffect(() => {
    previousPage.current = page;
    document.querySelector('main')?.scrollTo(0, 0);
  }, [page]);
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key === 'Escape' && !event.defaultPrevented && !document.querySelector('dialog[open]') && page !== 'home') {
        if (page === 'video') go(`${getMedia(route[1]).kind === 'Movies' ? 'movies' : 'series'}/${route[1]}`);
        else if (page === 'catch-player') go(`catchup/${route[1]}`);
        else if (page === 'youtube-player' || page === 'pair') go('youtube');
        else if (page === 'catchup') go(route[1] ? `live/${route[1]}` : 'live');
        else if (page === 'profiles' || page === 'portals') go('settings');
        else if (route.length > 1) go(page);
        else go('home');
      }
      if (!event.ctrlKey && !event.metaKey && event.key === '/' && !document.querySelector('dialog[open]') && !(event.target instanceof HTMLInputElement)) {
        event.preventDefault();
        go('search');
      }
    }
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [go, page, route]);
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
          if (entry.id.startsWith('recording-')) return { ...entry, size: 'Recording' };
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
    if (getMedia(id).kind === 'YouTube') return;
    updateProfile(current => ({ ...current, favorites: toggle(current.favorites, id) }));
  }
  function visible(item: Media) {
    return item.kind === 'YouTube' ? state.google : !profile.excluded[item.kind].includes(item.category) && (item.kind !== 'Live TV' || item.category !== 'Adult' || !!profile.adultUnlocked);
  }
  function open(item: Media) {
    if (item.kind === 'Live TV' && item.category !== 'Adult') {
      updateProfile(current => ({
        ...current,
        recentChannels: [item.id, ...(current.recentChannels ?? (current.name === 'Personal' ? recentChannels : [])).filter(id => id !== item.id)].slice(0, 12),
      }));
    }
    const fullscreen = item.kind === 'Live TV' && page !== 'live' ? '/play' : '';
    go(`${({ Movies: 'movies', 'TV Series': 'series', 'Live TV': 'live', YouTube: 'youtube-player' })[item.kind]}/${item.id}${fullscreen}`);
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
      const entry = { id, mediaId: item.id, detail, status: id.startsWith('recording-') ? 'Downloading' as const : 'Queued' as const, percent: 0, size: id.startsWith('recording-') ? 'Recording' : 'Waiting' };
      return { ...current, downloads: existing ? current.downloads.map(row => row.id === id ? entry : row) : [...current.downloads, entry] };
    });
    setNotice(`${item.title} added to Downloads`);
  }

  const finished = useRef<string[] | undefined>(undefined);
  useLayoutEffect(() => { if (page !== 'home') finished.current = undefined; }, [page]);
  let content;
  switch (page) {
    case 'home': content = <Home finished={finished.current} />; break;
    case 'live': content = <Live focusChannels={previousPage.current === 'catchup' && !document.activeElement?.closest('.sidebar nav')} />; break;
    case 'catchup': content = <Catchup />; break;
    case 'movies': case 'series': content = route[1] ? <Details key={route.slice(1, 4).join('/')} item={getMedia(route[1])} /> : <Browse key={page} section={page === 'movies' ? 'Movies' : 'TV Series'} />; break;
    case 'search': case 'favorites': case 'history': content = <LibraryList key={route.join('/')} mode={page === 'search' ? 'Search' : page === 'favorites' ? 'Favourites' : 'Watch History'} />; break;
    case 'categories': content = <ManageCategories />; break;
    case 'profiles': case 'portals': case 'settings': content = <SettingsPage />; break;
    case 'downloads': content = <Downloads />; break;
    case 'youtube': content = <YouTube />; break;
    case 'pair': content = <Pair />; break;
    case 'video': case 'catch-player': case 'youtube-player': content = <Player key={route.join('/')} mode={page} onEnded={() => { finished.current = route; go('home', true); }} />; break;
    default: content = <Home />;
  }
  const player = ['video', 'catch-player', 'youtube-player'].includes(page);
  const active = ({ video: page === 'video' && getMedia(route[1]).kind === 'Movies' ? 'movies' : 'series', 'catch-player': 'live', 'youtube-player': 'youtube', pair: 'youtube', profiles: 'settings', portals: 'settings', categories: 'settings' } as Record<string, string>)[page] ?? page;
  return <SessionContext.Provider value={{ route, go, state, setState, profile, updateProfile, favorite, visible, open, start, download, setModal }}>
    <div data-feature={active === 'catchup' ? 'live' : active}>
    {player ? content : <div className={`shell page-${page}`}><Sidebar active={active} routeKey={route.join('/')} /><main id="content">{content}</main></div>}
    {modal && <ModalView key={JSON.stringify(modal)} modal={modal} />}
    {notice && <div className="toast" role="status">{notice}<Button onClick={() => { setNotice(''); go('downloads'); }}>Downloads</Button></div>}
    </div>
  </SessionContext.Provider>;
}
createRoot(document.getElementById('root')!).render(<App />);
