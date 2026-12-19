import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, Eye, EyeOff, Grid2X2, Heart, Link2, List, ListVideo, Plus, RefreshCw, Search, Unlink } from 'lucide-react';
import { ServerError } from './server-api';
import { QRCodeSVG } from 'qrcode.react';
import type { ServerApi, YouTubeChannel, YouTubePlaylist, YouTubeVideo, YouTubeStatus, YouTubePage } from './server-api';
import type { SavedGrant, ServerBridge } from './server-bridge';
import { isTv } from './platform';
import { Tabs, ActionDialog, BrowseLoadMarker, Button, Dialog, HoldButton, Card, Empty, Filter, Heading, IconButton, RefreshIndicator, runRemoteColor, Row, RowArtwork, WatchNextGlyph, useIsMobile } from './ui';
import { browseSelectionDelay, deferBrowseRead, useBackLayer, useViewState } from './navigation';
import { BrowseOrderControls, useBrowsePreferences } from './browse-order';

type Props = { api: ServerApi; bridge: ServerBridge; grant: SavedGrant; revision?: number };
const message = (e: unknown) => e instanceof Error ? e.message : 'YouTube operation failed';
const matches = (value: string, filter: string) => value.toLowerCase().includes(filter.trim().toLowerCase());
const byDate = (a: YouTubeVideo, b: YouTubeVideo) => b.published.localeCompare(a.published);

const libraries = ['Subscriptions', 'Playlists'];

function MobileLibrarySelector({ options, value, change }: { options: string[]; value: string; change: (value: string) => void }) {
  const [open, setOpen] = useState(false);
  const close = () => setOpen(false);
  const initialFocus = useRef<HTMLButtonElement>(null);
  useBackLayer(open, close);
  return <>
    <Button className="library-selector" aria-haspopup="dialog" aria-expanded={open}
      onClick={() => setOpen(true)}>{value}<ChevronDown size={16} /></Button>
    {open && <Dialog title="YouTube library" close={close} initialFocus={initialFocus}>
      <div className="sort-options">{options.map(name =>
        <Button key={name} ref={name === value ? initialFocus : undefined} primary={name === value}
          aria-pressed={name === value} onClick={() => { close(); if (name !== value) change(name); }}>{name}</Button>)}</div>
    </Dialog>}
  </>;
}

function useStatus(api: ServerApi, revision = 0) {
  const [value, setValue] = useState<YouTubeStatus>();
  const [error, setError] = useState('');
  const generation = useRef(0);
  async function refresh() {
    const id = ++generation.current;
    try {
      const result = await api.youtubeStatus();
      if (id === generation.current) { setValue(result); setError(''); }
    } catch (e) {
      if (id === generation.current) { setValue(undefined); setError(message(e)); }
    }
  }
  useEffect(() => {
    void refresh();
    const onFocus = () => void refresh();
    window.addEventListener('focus', onFocus);
    return () => { generation.current++; window.removeEventListener('focus', onFocus); };
  }, [api, revision]);
  return { value, error, refresh };
}

export function YouTubeSettings({ api, revision = 0 }: Props) {
  const status = useStatus(api, revision);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [authorization, setAuthorization] = useState<{ url: string; user_code: string; until: number }>();
  useEffect(() => {
    if (!authorization) return;
    if (status.value?.connected) { setAuthorization(undefined); return; }
    const timer = window.setInterval(() => {
      if (Date.now() >= authorization.until) {
        setAuthorization(undefined); setError('Authorization expired. Connect again.');
      } else void status.refresh();
    }, 4000);
    return () => window.clearInterval(timer);
  }, [authorization, status.value?.connected, api]);
  async function connect() {
    setBusy(true); setError('');
    try {
      const result = await api.youtubeConnect();
      setAuthorization({ ...result, until: Date.now() + result.expires_seconds * 1000 });
    } catch (e) { setError(message(e)); }
    finally { setBusy(false); }
  }
  async function disconnect() {
    setBusy(true); setError('');
    try {
      await api.youtubeDisconnect();
      setAuthorization(undefined);
      await status.refresh();
    } catch (e) { setError(message(e)); }
    finally { setBusy(false); }
  }
  const statusText = status.value?.reauthorization_required ? 'Google authorization needs to be renewed. Connect Google again.' : status.value
    ? (status.value.connected ? 'Connected to Google' : status.value.configured ? 'No account connected' : 'Server configuration required')
    : status.error ? 'Unable to check Google status' : 'Checking server configuration…';
  const statusDot = status.value?.reauthorization_required ? 'Reconnect required' : status.value
    ? (status.value.connected ? 'Connected' : status.value.configured ? 'Disconnected' : 'Not configured')
    : status.error ? 'Unavailable' : 'Loading…';
  return <>
    <p className="muted">Connect a Google account for the active IPTV profile. Read-only access to subscriptions, playlists and video metadata.</p>
    <div className="account-box"><span className="avatar">G</span><div><strong>Google account</strong>
      <small>{statusText}</small>
      <small className={status.value?.connected ? 'good' : 'muted'}>● {statusDot}</small></div>
      <Button disabled={busy || !status.value?.can_manage} onClick={() => status.value?.connected ? void disconnect() : void connect()}>{status.value?.connected ? 'Disconnect' : 'Connect Google'}</Button>
    </div>
    {authorization && <section className="youtube-auth" aria-label="Google device authorization">
      <h3>Authorize on your phone or computer</h3>
      <div className="youtube-auth-layout">
        <div className="youtube-auth-qr">
          <QRCodeSVG value={authorization.url} size={240} marginSize={4} level="M" title="Google device authorization URL" />
          <small>Scan with your phone</small>
        </div>
        <div className="youtube-auth-instructions">
          <p className="muted">Scan the QR code or visit</p>
          <strong className="youtube-auth-url">{authorization.url.replace(/^https:\/\//, '')}</strong>
          <p className="muted">Enter this code:</p>
          <strong className="youtube-auth-code">{authorization.user_code}</strong>
          <p className="muted">Finish signing in on your other device.</p>
          <Button onClick={() => void status.refresh()}>Check connection</Button>
        </div>
      </div>
    </section>}
    {status.error && <p role="alert">{status.error} <Button onClick={() => void status.refresh()}>Retry</Button></p>}
    {error && <p role="alert">{error}</p>}
    <p className="muted">Playback and resume are handled by the external YouTube app. Media Hub marks a video watched when launched, not when playback finishes.</p>
    <p className="footnote">Google credentials are encrypted on the server. No YouTube playback history is retrieved. Disconnect removes authorization for this profile only. To revoke Google access for the application across profiles, manage access at security.google.com/settings/security/permissions. YouTube Terms: youtube.com/t/terms. Google Privacy Policy: policies.google.com/privacy.</p>
  </>;
}

const itemKey = (item: { id: string; entry_id?: string }) => item.entry_id ?? item.id;

export function usePage<T extends { id: string }>(key: string, enabled: boolean, load: (page?: string, force?: boolean) => Promise<YouTubePage<T>>, revision = 0, delay = 0) {
  const [state, setState] = useState<{ key: string; items: T[]; next?: string | null; loading: boolean; refreshing: boolean; error?: string; partial?: boolean; total?: number | null; pageSize?: number }>({ key, items: [], loading: enabled, refreshing: enabled });
  const generation = useRef(0);
  const latest = useRef({ key, enabled, load, state });
  latest.current = { key, enabled, load, state };
  const fetchPage = useCallback(async (more = false, force = false) => {
    const { key: activeKey, enabled: isEnabled, load: activeLoad, state: activeState } = latest.current;
    if (!isEnabled || (more && (activeState.key !== activeKey || !activeState.next || activeState.refreshing))) return;
    const id = ++generation.current;
    const token = more ? activeState.next ?? undefined : undefined;
    setState(old => {
      const keep = old.key === activeKey;
      const items = keep ? old.items : [];
      return { ...old, key: activeKey, items, total: keep ? old.total : undefined, loading: items.length === 0, refreshing: true, error: undefined };
    });
    try {
      const result = await activeLoad(token, force);
      if (generation.current !== id) return;
      setState(old => {
        const merged = new Map((more && old.key === activeKey ? old.items : []).map(item => [itemKey(item), item]));
        for (const item of result.items) merged.set(itemKey(item), item);
        return { key: activeKey, items: [...merged.values()], next: result.next, total: result.total ?? (more ? old.total : undefined), loading: false, refreshing: false, partial: result.partial || (more && old.partial), pageSize: result.items.length };
      });
    } catch (e) {
      if (generation.current === id) {
        setState(old => {
          const items = old.key === activeKey ? old.items : [];
          return { key: activeKey, items, next: token, loading: false, refreshing: false, error: message(e) };
        });
      }
    }
  }, []);
  useEffect(() => {
    let cancel: (() => void) | undefined;
    if (enabled) cancel = deferBrowseRead(() => void fetchPage(), delay);
    else setState({ key, items: [], loading: false, refreshing: false });
    return () => { generation.current++; cancel?.(); };
  }, [key, revision, enabled, fetchPage, delay]);
  const current: typeof state = state.key === key && enabled ? state : { key, items: [], loading: enabled, refreshing: enabled };
  const updateItem = (id: string, patch: Partial<T>) => setState(old => old.key === key
    ? { ...old, items: old.items.map(item => item.id === id ? { ...item, ...patch } : item) }
    : old);
  return { ...current, fetchPage, updateItem };
}

export type PlaylistTail = { id: string; items: YouTubeVideo[]; next?: string | null };
export type YouTubeReturn = { kind: 'youtube'; video: YouTubeVideo; playlist?: PlaylistTail };
export type LaunchVideo = (video: YouTubeVideo, playlist?: PlaylistTail) => Promise<void>;

// External players expose no end event. Wait for a real departure and return,
// even when the watched request resolves after the app regains focus.
export function useYouTubeLaunch({ api, bridge, grant }: Props, entry: number, onReturn: (target: YouTubeReturn) => void): LaunchVideo {
  const pending = useRef<AbortController | undefined>(undefined);
  useEffect(() => () => pending.current?.abort(), [api, entry]);
  return async (video, playlist) => {
    pending.current?.abort();
    const controller = pending.current = new AbortController();
    const { signal } = controller;
    let away = false, returned = false, saved = false;
    const finish = () => {
      if (!signal.aborted && returned && saved) {
        controller.abort();
        onReturn({ kind: 'youtube', video, playlist });
      }
    };
    const leave = () => { away = true; };
    const onReturnToApp = () => { returned = true; finish(); };
    const resume = () => { if (away && !document.hidden) onReturnToApp(); };
    window.addEventListener('blur', leave, { signal });
    window.addEventListener('focus', resume, { signal });
    document.addEventListener('visibilitychange', () => document.hidden ? leave() : resume(), { signal });
    try {
      await bridge.openExternal(grant.id, 'https://www.youtube.com/watch?v=' + encodeURIComponent(video.id), onReturnToApp, signal);
      await api.setYouTubeWatched(video.id, true, video);
      api.invalidate('youtube');
      saved = true;
      finish();
    } catch (error) {
      controller.abort();
      throw error;
    }
  };
}

export function ServerYouTube({ api, bridge, grant, launch, settings, revision, initialChannel, initialVideoId, prefKey = 'media-hub-browse:youtube' }: Props & {
  launch: LaunchVideo; settings: () => void; revision: number; initialChannel?: YouTubeChannel; initialVideoId?: string; prefKey?: string;
}) {
  const isMobile = useIsMobile();
  const LibraryTabs = isMobile ? MobileLibrarySelector : Tabs;
  const status = useStatus(api);
  const connected = status.value?.connected === true;
  const [tab, setTab] = useViewState('youtube-tab', 'Subscriptions');
  const playlists = tab === 'Playlists';
  const [playlist, setPlaylist] = useViewState<YouTubePlaylist | undefined>('youtube-playlist', undefined);
  const [playlistFavorites, setPlaylistFavorites] = useViewState('youtube-playlist-favorites', false);
  const [adding, setAdding] = useState(false);
  const linkInput = useRef<HTMLInputElement>(null);
  const [linkError, setLinkError] = useState('');
  const [channel, setChannel] = useViewState<YouTubeChannel | undefined>('youtube-channel', initialChannel);
  const [search, setSearch] = useViewState('youtube-filter', '');
  const [searchOpen, setSearchOpen] = useState(false);
  const searchButtonRef = useRef<HTMLButtonElement>(null);
  const [query, setQuery] = useViewState('youtube-query', '');
  const [{ sort, fallback, list, pinFavorites }, updatePrefs] = useBrowsePreferences(prefKey, 'youtube');
  const [selected, setSelected] = useState<YouTubeVideo>();
  const [favoritesOnly, setFavoritesOnly] = useViewState('youtube-favorites-only', false);
  const [unwatchedOnly, setUnwatchedOnly] = useViewState('youtube-unwatched-only', false);
  const [actionError, setActionError] = useState('');
  const [menuChannel, setMenuChannel] = useState<YouTubeChannel>();
  const [actionBusy, setActionBusy] = useState(false);
  const launching = useRef(false);
  useBackLayer(adding, () => { if (!actionBusy) setAdding(false); });
  useBackLayer(!!menuChannel, () => setMenuChannel(undefined));
  useBackLayer(!!selected, () => setSelected(undefined));
  const [scrolledVideo, setScrolledVideo] = useViewState('youtube-target-scrolled', false);
  const library = usePage('playlists', connected && playlists, (page, force) => api.youtubePlaylists(page, force), revision);
  const openedCard = useRef<string | undefined>(undefined);
  const currentPlaylist = library.items.find(item => item.id === playlist?.id) ?? playlist;
  const entries = usePage(playlist?.id ?? '', connected && playlists && !!playlist,
    (page, force) => api.youtubePlaylistItems(playlist!.id, page, force), revision, browseSelectionDelay);
  const subs = usePage('subscriptions', connected && !playlists, (page, force) => api.youtubeSubscriptions(page, force), revision);
  // Keep uploads separate from search so the channel's watched toggle
  // always refers to the latest upload, not the current search or display sort.
  const uploads = usePage(channel?.id ?? '', connected && !playlists && !!channel, (page, force) => api.youtubeVideos(channel?.id, undefined, page, false, force), revision, browseSelectionDelay);
  const searchFeed = usePage(JSON.stringify([channel?.id, query, favoritesOnly]), connected && !playlists && (!channel || !!query), (page, force) => api.youtubeVideos(channel?.id, channel ? query : undefined, page, !channel && favoritesOnly, force), revision, browseSelectionDelay);
  const videos = playlists ? entries : channel && !query ? uploads : searchFeed;
  const menuUploads = usePage(menuChannel?.id ?? '', connected && !!menuChannel && menuChannel.id !== channel?.id,
    page => api.youtubeVideos(menuChannel?.id, undefined, page), revision);
  const latestUpload = [...uploads.items].sort(byDate)[0];
  const menuLatest = menuChannel?.id === channel?.id ? latestUpload : [...menuUploads.items].sort(byDate)[0];
  // Keep subscription order stable when focus switches from the feed to a channel.
  const knownDates = useRef(new Map<string, string>());
  const dates = new Map(knownDates.current);
  if (!channel) for (const video of searchFeed.items) {
    if (video.channel_id) dates.set(video.channel_id, video.published);
  }
  useEffect(() => { knownDates.current = dates; }, [dates]);
  const pinned = (a?: boolean, b?: boolean) => pinFavorites ? Number(!!b) - Number(!!a) : 0;
  const recent = (a?: number | null, b?: number | null) => sort === 'recent' ? (b ?? 0) - (a ?? 0) : 0;
  const byName = (a: string, b: string) => a.localeCompare(b) * (fallback === 'name_desc' ? -1 : 1);
  const playlistCards = library.items.filter(item => (!playlistFavorites || item.favorite) && matches(item.title, search));
  const filtered = playlists ? entries.items.filter(v => matches(v.title + ' ' + v.channel, search)) : videos.items
    .filter(v => (channel && query ? true : matches(v.title + ' ' + v.channel, search)) && (channel || !unwatchedOnly || !v.watched))
    .sort((a, b) => (channel ? recent(a.played_at, b.played_at)
      : pinned(a.channel_favorite, b.channel_favorite) || recent(a.channel_played_at, b.channel_played_at))
      || (fallback === 'updated' ? byDate(a, b) : byName(a.title, b.title)));
  const categories = playlists ? library : subs;
  const refreshing = categories.refreshing || videos.refreshing;
  const refresh = () => { void subs.fetchPage(); void uploads.fetchPage(); void searchFeed.fetchPage(); };
  const total = categories.total != null ? categories.total.toLocaleString() : categories.items.length + (categories.next ? '+' : '');
  const currentChannel = subs.items.find(c => c.id === channel?.id) ?? channel;
  useLayoutEffect(() => {
    if (playlists || !initialVideoId || scrolledVideo || !filtered.length) return;
    if (!filtered.some(video => video.id === initialVideoId)) return;
    const target = document.querySelector<HTMLElement>(`.youtube-feed [data-focus-id="${CSS.escape('youtube:' + initialVideoId)}"]`);
    if (!target) return;
    setScrolledVideo(true);
    target.scrollIntoView({ block: 'center', inline: 'nearest' });
    target.focus({ preventScroll: true });
  }, [playlists, initialVideoId, scrolledVideo, filtered, list]);
  function selectChannel(next?: YouTubeChannel) {
    setChannel(next); setSearch(''); setSearchOpen(false); setQuery(''); setActionError('');
  }
  useLayoutEffect(() => {
    if (!playlists || openedCard.current !== playlist?.id || !playlist || entries.loading) return;
    openedCard.current = undefined;
    if (document.activeElement !== document.body) return;
    const first = document.querySelector<HTMLElement>('.youtube-feed .card-link, .youtube-feed .row-main, .youtube-feed [role="alert"] button');
    (first ?? document.querySelector<HTMLElement>('.youtube-choices > [aria-pressed="true"]'))?.focus();
  }, [playlists, playlist, entries.loading]);
  function selectPlaylist(next?: YouTubePlaylist, favorites = false) {
    setPlaylist(next); setPlaylistFavorites(favorites);
    setSearch(''); setSearchOpen(false); setActionError('');
  }
  async function changeLink(value: string, add: boolean) {
    if (actionBusy) return;
    setActionBusy(true); setLinkError(''); setActionError('');
    try {
      const result = await api.setYouTubePlaylistLink(value.trim(), add);
      if (add && !result.updated) {
        setLinkError('This playlist is already in your library.');
        return;
      }
      setAdding(false);
      selectPlaylist();
      await library.fetchPage();
    } catch (error) {
      const showError = add ? setLinkError : setActionError;
      if (error instanceof ServerError && error.code === 'invalid_request') {
        showError('Enter a YouTube playlist URL or ID.');
      } else if (error instanceof ServerError && [404, 405].includes(error.status)) {
        showError('Playlist linking is unavailable on this server. Update or restart Media Hub and try again.');
      } else showError(message(error));
    } finally { setActionBusy(false); }
  }
  async function togglePlaylistFavorite(item: YouTubePlaylist) {
    if (actionBusy) return;
    setActionBusy(true); setActionError('');
    try {
      await api.setYouTubePlaylistFavorite(item.id, !item.favorite);
      library.updateItem(item.id, { favorite: !item.favorite });
      setPlaylist(old => old?.id === item.id ? { ...old, favorite: !item.favorite } : old);
    } catch (e) { setActionError(message(e)); }
    finally { setActionBusy(false); }
  }
  const artwork = (url?: string | null) => url ? (bridge.platform === 'android'
    ? '/artwork?' + new URLSearchParams({ grant: grant.id, url }) : url) : undefined;
  const searchLabel = playlists && !playlist ? 'Search playlists' : 'Search videos';
  const searchVisible = isTv || searchOpen || search.length > 0;
  const closeSearch = () => {
    setSearch('');
    if (query) setQuery('');
    setSearchOpen(false);
    requestAnimationFrame(() => searchButtonRef.current?.focus());
  };
  const videoTitle = (video: YouTubeVideo) => video.position == null ? video.title : (video.position + 1) + '. ' + video.title;
  function playVideo(video: YouTubeVideo) {
    const index = entries.items.findIndex(item => item.entry_id === video.entry_id);
    return launch(video, playlists && playlist && index >= 0
      ? { id: playlist.id, items: entries.items.slice(index + 1), next: entries.next } : undefined);
  }
  function openVideo(video: YouTubeVideo) {
    if (launching.current) return;
    launching.current = true;
    setActionError('');
    void playVideo(video)
      .then(() => videos.fetchPage(), e => setActionError(message(e)))
      .finally(() => { launching.current = false; });
  }
  async function channelAction(channel: YouTubeChannel, action: 'tracking' | 'watched' | 'favorite', latest?: YouTubeVideo) {
    if (actionBusy) return;
    setActionBusy(true); setActionError('');
    try {
      if (action === 'favorite') {
        await api.setYouTubeChannelFavorite(channel.id, !channel.favorite);
        subs.updateItem(channel.id, { favorite: !channel.favorite });
        setChannel(old => old?.id === channel.id ? { ...old, favorite: !channel.favorite } : old);
      } else if (action === 'watched') {
        latest ??= (await api.youtubeVideos(channel.id)).items.sort(byDate)[0];
        if (!latest || latest.channel_id !== channel.id) return;
        await api.setYouTubeWatched(latest.id, !latest.watched);
      } else {
        const tracked = !channel.watch_next_tracked;
        await api.changeYouTubeWatchNext(channel.id, tracked ? 'add' : 'hide');
        subs.updateItem(channel.id, { watch_next_tracked: tracked });
        setChannel(old => old?.id === channel.id ? { ...old, watch_next_tracked: tracked } : old);
      }
      setMenuChannel(undefined);
      refresh();
    } catch (e) { setActionError(message(e)); }
    finally { setActionBusy(false); }
  }
  async function toggleVideoWatched(video: YouTubeVideo) {
    if (actionBusy) return;
    setActionBusy(true); setActionError('');
    try {
      await api.setYouTubeWatched(video.id, !video.watched);
      videos.updateItem(video.id, { watched: !video.watched });
      if (playlists) await entries.fetchPage();
      else refresh();
    } catch (e) { setActionError(message(e)); }
    finally { setActionBusy(false); }
  }
  function videoFavorite(video: YouTubeVideo) {
    if (currentPlaylist) return () => void togglePlaylistFavorite(currentPlaylist);
    if (!video.channel_id) return undefined;
    const source = subs.items.find(item => item.id === video.channel_id) ??
      { id: video.channel_id, title: video.channel, favorite: video.channel_favorite };
    return () => void channelAction(source, 'favorite');
  }
  return <>
    <Heading title="YouTube" browseToolbar="results">{connected && <>
      <div className="browse-actions" role="group" aria-label="Video controls">
        <IconButton label={refreshing ? 'Refreshing…' : 'Refresh'} aria-busy={refreshing} disabled={refreshing} onClick={() => { void categories.fetchPage(false, true); void videos.fetchPage(false, true); }}><RefreshCw /></IconButton>
        <IconButton label="List view" aria-pressed={list} onClick={() => updatePrefs({ list: true })}><List /></IconButton>
        <IconButton label="Grid view" aria-pressed={!list} onClick={() => updatePrefs({ list: false })}><Grid2X2 /></IconButton>
        {!playlists && <BrowseOrderControls kind="youtube" sort={sort} pinFavorites={pinFavorites} favoritesOnly={favoritesOnly} hidePin={!!channel} iconOnly={!isTv}
          changeSort={sort => updatePrefs({ sort })} changePin={pinFavorites => updatePrefs({ pinFavorites })} />}
        {!playlists && !channel && (!isTv
          ? <IconButton label="Unwatched only" aria-pressed={unwatchedOnly} onClick={() => setUnwatchedOnly(value => !value)}><EyeOff /></IconButton>
          : <Button aria-pressed={unwatchedOnly} primary={unwatchedOnly} onClick={() => setUnwatchedOnly(value => !value)}>Unwatched only</Button>)}
        {!isTv && (isMobile || !searchVisible) && <IconButton ref={searchButtonRef} label={searchVisible ? 'Hide search' : searchLabel}
          aria-expanded={searchVisible} aria-pressed={searchVisible} onClick={() => { if (searchVisible) closeSearch(); else setSearchOpen(true); }}><Search /></IconButton>}
      </div>
      {searchVisible && <form className="browse-search-form" onSubmit={e => { e.preventDefault(); setQuery(!playlists && channel ? search.trim() : ''); }}>
        <Filter label={searchLabel + "..."} value={search} autoFocus={!isTv && searchOpen} onClose={!isTv ? closeSearch : undefined}
          change={value => { setSearch(value); if (!value.trim() && query) setQuery(''); }} />
      </form>}
    </>}</Heading>
    {refreshing && <RefreshIndicator />}
    {actionError && <p role="alert">{actionError}</p>}
    {status.error && <p role="alert">{status.error} <Button onClick={() => void status.refresh()}>Retry</Button></p>}
    {!status.value ? (!status.error && <p role="status">Checking YouTube account…</p>) : !connected ?
      <section className="panel connection-empty"><h2>Connect YouTube</h2>
        <p>{status.value.configured ? 'Connect a Google account to load subscriptions and playlists for this profile.' : 'YouTube must be configured on the server.'}</p>
        <Button primary onClick={settings}>YouTube Settings</Button></section> :
      <div className="browse-layout youtube-browse"><aside className="panel categories subscriptions youtube-subscriptions" data-browse-pane="subscriptions" aria-label={tab} aria-busy={categories.refreshing || undefined}>
        <header className="youtube-tabs" data-browse-toolbar="subscriptions">
          <LibraryTabs options={libraries} value={tab}
            change={value => { setTab(value); setSearch(''); setQuery(''); setSearchOpen(false); setActionError(''); }} />
        </header>
        {playlists && <Button aria-label="Add playlist" onClick={() => { setLinkError(''); setAdding(true); }}>
          <Plus size={18}/>{!isMobile && <strong>Add playlist</strong>}
        </Button>}
        <div className="youtube-choices" key={tab}>
        {playlists ? <>
          <Button selectOnFocus primary={!playlist && !playlistFavorites} aria-pressed={!playlist && !playlistFavorites} aria-label="All playlists" onClick={() => selectPlaylist()}>
            <ListVideo size={16}/><strong>All playlists</strong><small className="subscription-count">{total}</small>
          </Button>
          <Button selectOnFocus primary={playlistFavorites} aria-pressed={playlistFavorites} aria-label="Favourites" onClick={() => selectPlaylist(undefined, true)}>
            <Heart size={16}/><strong>Favourites</strong>
          </Button>
          {library.items.map(item => <Button selectOnFocus key={item.id} data-focus-id={'playlist:' + item.id}
            primary={playlist?.id === item.id} aria-pressed={playlist?.id === item.id} aria-label={item.title} title={item.title}
            onKeyDown={event => runRemoteColor(event, { ColorF2Yellow: () => void togglePlaylistFavorite(item) })}
            onClick={() => selectPlaylist(item)}>
            {item.linked && <Link2 size={16}/>}{item.favorite && <Heart size={16} fill="currentColor" className="accent" />}<strong>{item.title}</strong>
            <small className="subscription-count">{item.video_count?.toLocaleString()}</small>
          </Button>)}
        </> : <>
        <Button selectOnFocus primary={!channel && !favoritesOnly} aria-pressed={!channel && !favoritesOnly} aria-label="All subscriptions" onClick={() => { if (!channel && !favoritesOnly) return; setFavoritesOnly(false); selectChannel(); }}><ListVideo size={16}/><strong>All subscriptions</strong><small className="subscription-count">{total}</small></Button>
        <Button selectOnFocus primary={favoritesOnly} aria-pressed={favoritesOnly} aria-label="Favourites" onClick={() => { if (favoritesOnly) return; setFavoritesOnly(true); selectChannel(); }}><Heart size={16}/><strong>Favourites</strong></Button>
        {[...subs.items].sort((a, b) => pinned(a.favorite, b.favorite) || recent(a.played_at, b.played_at)
          || (fallback === 'updated' ? (dates.get(b.id) ?? '').localeCompare(dates.get(a.id) ?? '') : 0)
          || byName(a.title, b.title)).map(c =>
          <HoldButton selectOnFocus key={c.id} onHold={() => { setActionError(''); setMenuChannel(c); }}
            onKeyDownCapture={event => runRemoteColor(event, {
              ColorF1Green: () => void channelAction(c, 'watched', channel?.id === c.id && !uploads.refreshing ? latestUpload : undefined),
              ColorF2Yellow: () => void channelAction(c, 'favorite'),
            })} data-focus-id={'subscription:' + c.id} primary={channel?.id === c.id && !favoritesOnly} aria-pressed={channel?.id === c.id && !favoritesOnly} aria-label={c.title} title={c.title} onClick={() => { if (channel?.id === c.id && !favoritesOnly) return; setFavoritesOnly(false); selectChannel(c); }}>
            {c.favorite && <Heart size={16} fill="currentColor" className="accent" aria-hidden="true" />}<strong>{c.title}</strong>
            <small className="subscription-count" title={c.video_count == null ? 'Video count unavailable' : 'Public videos'} aria-label={c.video_count == null ? 'Video count unavailable' : c.video_count.toLocaleString() + ' public videos'}>{c.video_count == null ? '—' : c.video_count.toLocaleString()}</small>
          </HoldButton>)}
        </>}
        {categories.error && <p role="alert">{categories.error}</p>}
        {categories.next && <BrowseLoadMarker key={tab} shown={categories.items.length} busy={categories.refreshing} loadMore={() => void categories.fetchPage(true)} />}
        {categories.error && <Button onClick={() => void categories.fetchPage(!!categories.next)}>Retry {tab.toLowerCase()}</Button>}
        </div>
      </aside><section className="youtube-feed" data-browse-pane="results" aria-busy={videos.refreshing || undefined} aria-label={playlists && !playlist ? 'YouTube playlists' : 'YouTube videos'}>
        {playlists && <div className="youtube-feed-heading">
          <div className="youtube-feed-label"><h3>{currentPlaylist?.title ?? (playlistFavorites ? 'Favourites' : 'All playlists')}</h3>
            <small>{currentPlaylist ? (currentPlaylist.linked ? 'Linked · Playlist order' : 'Playlist order') : 'Liked videos and your playlists'}</small>
          </div>
          {currentPlaylist && <div className="youtube-channel-actions" data-tv-color-scope data-browse-toolbar="results">
            <IconButton data-tv-color="yellow" className={`favorite detail-icon-action ${currentPlaylist.favorite ? 'is-favorite' : ''}`}
              label={currentPlaylist.favorite ? 'Remove playlist from favourites' : 'Add playlist to favourites'}
              aria-pressed={!!currentPlaylist.favorite} disabled={actionBusy} onClick={() => void togglePlaylistFavorite(currentPlaylist)}>
              <Heart fill={currentPlaylist.favorite ? 'currentColor' : 'none'} />
            </IconButton>
            {currentPlaylist.linked && <IconButton className="detail-icon-action" label="Remove link from Media Hub"
              disabled={actionBusy} onClick={() => void changeLink(currentPlaylist.id, false)}><Unlink /></IconButton>}
          </div>}
        </div>}
        {playlists && !playlist && <>
          <div className={list ? 'list-results' : 'poster-grid video-grid'}>{playlistCards.map(item => {
            const detail = item.video_count == null ? 'YouTube' : item.video_count.toLocaleString() + (item.video_count === 1 ? ' video' : ' videos');
            const open = () => { openedCard.current = item.id; selectPlaylist(item); };
            return list ? <Row key={item.id} focusId={'playlist-card:' + item.id} title={item.title} detail={detail}
              leading={<RowArtwork src={artwork(item.artwork)} kind="video" />} open={open} remoteFavorite={() => void togglePlaylistFavorite(item)} />
              : <Card key={item.id} item={{ id: 'playlist-card:' + item.id, title: item.title, category: 'Playlist',
                kind: 'YouTube', color: '#374958', meta: detail, artwork: artwork(item.artwork) }} open={open} caption={detail} remoteFavorite={() => void togglePlaylistFavorite(item)} />;
          })}</div>
          {!playlistCards.length && !library.refreshing && !library.next && !library.error && <Empty>No playlists found</Empty>}
          {library.next && <BrowseLoadMarker shown={library.items.length} busy={library.refreshing} loadMore={() => void library.fetchPage(true)} />}
        </>}
        {!playlists && !currentChannel && <div className="youtube-feed-heading"><div className="youtube-feed-label"><h3>{favoritesOnly ? 'Favourites' : 'All subscriptions'}</h3><small>Latest upload per channel · Newest first</small></div></div>}
        {!playlists && currentChannel && <div className="youtube-feed-heading">
          <div className="youtube-feed-label"><h3>{currentChannel.title}{currentChannel.video_count != null && !query ? ' (' + currentChannel.video_count.toLocaleString() + ')' : ''}</h3>
            <small>{query ? 'YouTube search results' : 'Channel uploads'}</small>
          </div>
          <div className="youtube-channel-actions" data-tv-color-scope data-browse-toolbar="results" role="group" aria-label="Channel actions">
            <IconButton data-tv-color="yellow" className={`favorite detail-icon-action ${currentChannel.favorite ? 'is-favorite' : ''}`} label={currentChannel.favorite ? 'Remove channel from favourites' : 'Add channel to favourites'} aria-pressed={!!currentChannel.favorite} disabled={actionBusy} onClick={() => void channelAction(currentChannel, 'favorite')}><Heart fill={currentChannel.favorite ? 'currentColor' : 'none'} /></IconButton>
            <IconButton data-tv-color="green" className={`detail-icon-action ${latestUpload?.watched ? 'selected' : ''}`} label={latestUpload?.watched ? 'Mark latest unwatched' : 'Mark latest watched'} aria-pressed={!!latestUpload?.watched} disabled={actionBusy || uploads.refreshing || !latestUpload} onClick={() => void channelAction(currentChannel, 'watched', latestUpload)}>{latestUpload?.watched ? <Eye /> : <EyeOff />}</IconButton>
            <IconButton data-focus-id="youtube-watch-next" className={`detail-icon-action ${currentChannel.watch_next_tracked ? 'selected' : ''}`}
              label={currentChannel.watch_next_tracked ? 'Remove from Watch Next' : 'Add to Watch Next'}
              aria-pressed={!!currentChannel.watch_next_tracked} aria-disabled={actionBusy} aria-busy={actionBusy}
              onClick={() => void channelAction(currentChannel, 'tracking')}><WatchNextGlyph /></IconButton>
          </div>
        </div>}
        {(!playlists || playlist) && <>
        {videos.error && <p role="alert">{videos.error}{videos.items.length > 0 && ' Showing previously loaded videos.'} <Button onClick={() => void videos.fetchPage(!!videos.next)}>Retry videos</Button></p>}
        {videos.partial && <p role="status">Some channel uploads could not be loaded. Refresh to retry.</p>}
        {filtered.length ? list ? <div className="list-results">{filtered.map(v => <Row key={itemKey(v)} focusId={'youtube:' + itemKey(v)} title={videoTitle(v)} detail={v.channel + (v.watched ? ' · Watched' : '')}
          leading={<RowArtwork src={artwork(v.artwork)} kind="video" />}
          open={() => openVideo(v)} remoteWatched={() => void toggleVideoWatched(v)} remoteFavorite={videoFavorite(v)} onHold={() => setSelected(v)} />)}</div>
        : <div className="poster-grid video-grid">{filtered.map(v => <Card key={itemKey(v)} item={{
          id: 'youtube:' + itemKey(v), title: videoTitle(v), category: v.channel, kind: 'YouTube', color: '#374958',
          meta: v.channel, artwork: artwork(v.artwork),
        }} open={() => openVideo(v)} remoteWatched={() => void toggleVideoWatched(v)} remoteFavorite={videoFavorite(v)} onHold={() => setSelected(v)} watched={!!v.watched} caption={v.channel} />)}</div> : !videos.loading && !videos.next && !videos.error && <Empty>No videos found</Empty>}
        {videos.next && !videos.error && <BrowseLoadMarker key={videos.next} shown={videos.items.length} batchSize={videos.pageSize ?? 50} busy={videos.refreshing} loadMore={() => void videos.fetchPage(true)} />}
        </>}
      </section></div>}
    {adding && connected && <Dialog title="Add playlist" initialFocus={linkInput} close={() => { if (!actionBusy) setAdding(false); }}>
      <form className="editor" onSubmit={event => { event.preventDefault(); void changeLink(linkInput.current!.value, true); }}>
        <label>YouTube playlist URL or ID<input ref={linkInput} required maxLength={2048} autoComplete="off"
          spellCheck={false} autoCapitalize="none" readOnly={actionBusy} onChange={() => setLinkError('')} /></label>
        {linkError && <p role="alert">{linkError}</p>}
        <footer><Button disabled={actionBusy} onClick={() => setAdding(false)}>Cancel</Button>
          <Button primary type="submit" disabled={actionBusy}>{actionBusy ? 'Adding…' : 'Add'}</Button></footer>
      </form>
    </Dialog>}
    {menuChannel && connected && <ActionDialog title={menuChannel.title} subtitle="YouTube subscription"
      busy={actionBusy} error={actionError || menuUploads.error} close={() => setMenuChannel(undefined)} actions={[
        { label: menuChannel.favorite ? 'Remove channel from favourites' : 'Add channel to favourites', primary: true, remoteColor: 'yellow',
          run: () => void channelAction(menuChannel, 'favorite') },
        { label: menuLatest?.watched ? 'Mark latest unwatched' : 'Mark latest watched', remoteColor: 'green',
          disabled: !menuLatest || menuLatest.channel_id !== menuChannel.id || (menuChannel.id === channel?.id ? uploads.refreshing : menuUploads.refreshing),
          run: () => void channelAction(menuChannel, 'watched', menuLatest) },
        { label: menuChannel.watch_next_tracked ? 'Remove from Watch Next' : 'Add to Watch Next',
          run: () => void channelAction(menuChannel, 'tracking') },
      ]} />}
    {selected && connected && <VideoDetails key={selected.id}
      startFrom={!playlists && channel && !favoritesOnly && selected.channel_id === channel.id ? async () => {
        await api.changeYouTubeWatchNext(channel.id, 'startfrom', selected.id);
        subs.updateItem(channel.id, { watch_next_tracked: true });
        setChannel(old => old?.id === channel.id ? { ...old, watch_next_tracked: true } : old);
        refresh();
      } : undefined} api={api} launch={playVideo} video={selected} close={() => setSelected(undefined)} queueChanged={() => void videos.fetchPage()} />}
  </>;
}

export function VideoDetails({ api, launch, video, close, queued = false, queueChanged, onGoToVideo, startFrom }: { api: ServerApi; launch: LaunchVideo;
  video: YouTubeVideo; close: () => void; queued?: boolean; queueChanged?: () => void; onGoToVideo?: () => void; startFrom?: () => Promise<void>;
}) {
  const [inQueue, setInQueue] = useState(queued);
  const [watched, setWatched] = useState(!!video.watched);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const latest = useRef({ close, queueChanged });
  latest.current = { close, queueChanged };
  async function mark(value: boolean) {
    await api.setYouTubeWatched(video.id,value);
    setWatched(value);
    if (value) setInQueue(false);
    latest.current.queueChanged?.();
  }
  async function play() {
    setBusy(true); setError('');
    try {
      await launch(video);
      latest.current.queueChanged?.();
      latest.current.close();
    } catch (e) { setError(message(e)); }
    finally { setBusy(false); }
  }
  const markAction = {
    label: watched ? 'Mark as unwatched' : 'Mark as watched',
    remoteColor: 'green' as const,
    primary: queued,
    run: () => { setBusy(true); setError(''); void mark(!watched).catch(e => setError(message(e))).finally(() => setBusy(false)); },
  };
  const playAction = {label:'Play on YouTube', primary: !queued, run: () => void play()};
  return <ActionDialog title={video.title} subtitle={video.channel + ' · YouTube' + (queued ? ' · Watch Next' : '')}
    note={queued ? undefined : 'Playing opens YouTube and marks the video watched.'} close={close} busy={busy} error={error}
    actions={[
      ...(queued ? [{ label: 'Mark as watched', remoteColor: 'green' as const, primary: true, run: () => { setBusy(true); setError(''); void mark(true).then(() => latest.current.close(), e => setError(message(e))).finally(() => setBusy(false)); } }] : [playAction, markAction]),
      ...(startFrom ? [{ label: 'Watch from this video', run: () => {
        setBusy(true); setError('');
        void startFrom().then(() => latest.current.close(), e => setError(message(e))).finally(() => setBusy(false));
      } }] : []),
      ...(onGoToVideo ? [{ label: 'Go to video', run: onGoToVideo }] : []),
      ...(queued && video.automatic_next && video.channel_id ? [{
        label:'Remove from Watch Next',
        run: () => { setBusy(true); setError(''); void api.changeYouTubeWatchNext(video.channel_id!,'hide').then(() => { latest.current.queueChanged?.(); latest.current.close(); },e => setError(message(e))).finally(() => setBusy(false)); },
      }] : []),
      ...(!video.automatic_next ? [{
        label: inQueue ? 'Remove from Watch Next' : 'Add to Watch Next', disabled: watched,
        run: () => { setBusy(true); setError(''); void api.setYouTubeQueue(video.id,!inQueue).then(() => { setInQueue(!inQueue); latest.current.queueChanged?.(); if (queued) latest.current.close(); },e => setError(message(e))).finally(() => setBusy(false)); },
      }] : []),
    ]} />;
}
