import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Eye, EyeOff, Grid2X2, Heart, List, ListVideo, RefreshCw, Search } from 'lucide-react';
import { QRCodeSVG } from 'qrcode.react';
import type { ServerApi, YouTubeChannel, YouTubeVideo, YouTubeStatus, YouTubePage } from './server-api';
import type { SavedGrant, ServerBridge } from './server-bridge';
import { ActionDialog, BrowseLoadMarker, Button, HoldButton, Card, Empty, Filter, Heading, IconButton, Row, RowArtwork, WatchNextGlyph, useIsMobile } from './ui';
import { browseSelectionDelay, deferBrowseRead, useBackLayer, useViewState } from './navigation';
import { BrowseOrderControls, useBrowsePreferences } from './browse-order';

type Props = { api: ServerApi; bridge: ServerBridge; grant: SavedGrant; revision?: number };
const message = (e: unknown) => e instanceof Error ? e.message : 'YouTube operation failed';
const matches = (value: string, filter: string) => value.toLowerCase().includes(filter.trim().toLowerCase());
const byDate = (a: YouTubeVideo, b: YouTubeVideo) => b.published.localeCompare(a.published);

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
    <p className="muted">Connect a Google account for the active IPTV profile. Read-only access to subscriptions and video metadata.</p>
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
        const merged = new Map((more && old.key === activeKey ? old.items : []).map(item => [item.id, item]));
        for (const item of result.items) merged.set(item.id, item);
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

export async function launchYouTubeVideo(api: ServerApi, bridge: ServerBridge, grant: SavedGrant, video: YouTubeVideo) {
  await bridge.openExternal(grant.id, 'https://www.youtube.com/watch?v=' + encodeURIComponent(video.id));
  await api.setYouTubeWatched(video.id, true, video);
}

export function ServerYouTube({ api, bridge, grant, settings, revision, initialChannel, initialVideoId, prefKey = 'media-hub-browse:youtube' }: Props & {
  settings: () => void; revision: number; initialChannel?: YouTubeChannel; initialVideoId?: string; prefKey?: string;
}) {
  const isMobile = useIsMobile();
  const status = useStatus(api);
  const connected = status.value?.connected === true;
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
  const [channelBusy, setChannelBusy] = useState(false);
  const launching = useRef(false);
  useBackLayer(!!menuChannel, () => setMenuChannel(undefined));
  useBackLayer(!!selected, () => setSelected(undefined));
  const [scrolledVideo, setScrolledVideo] = useViewState('youtube-target-scrolled', false);
  const subs = usePage('subscriptions', connected, (page, force) => api.youtubeSubscriptions(page, force), revision);
  // Keep uploads separate from search so the channel's watched toggle
  // always refers to the latest upload, not the current search or display sort.
  const uploads = usePage(channel?.id ?? '', connected && !!channel, (page, force) => api.youtubeVideos(channel?.id, undefined, page, false, force), revision, browseSelectionDelay);
  const searchFeed = usePage(JSON.stringify([channel?.id, query, favoritesOnly]), connected && (!channel || !!query), (page, force) => api.youtubeVideos(channel?.id, channel ? query : undefined, page, !channel && favoritesOnly, force), revision, browseSelectionDelay);
  const videos = channel && !query ? uploads : searchFeed;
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
  const filtered = videos.items
    .filter(v => (channel && query ? true : matches(v.title + ' ' + v.channel, search)) && (channel || !unwatchedOnly || !v.watched))
    .sort((a, b) => (channel ? recent(a.played_at, b.played_at)
      : pinned(a.channel_favorite, b.channel_favorite) || recent(a.channel_played_at, b.channel_played_at))
      || (fallback === 'updated' ? byDate(a, b) : byName(a.title, b.title)));
  const refreshing = subs.refreshing || videos.refreshing;
  const refresh = () => { void subs.fetchPage(); void uploads.fetchPage(); void searchFeed.fetchPage(); };
  const totalSubs = subs.total != null ? subs.total.toLocaleString() : subs.items.length + (subs.next ? '+' : '');
  const currentChannel = subs.items.find(c => c.id === channel?.id) ?? channel;
  useLayoutEffect(() => {
    if (!initialVideoId || scrolledVideo || !filtered.length) return;
    if (!filtered.some(video => video.id === initialVideoId)) return;
    const target = document.querySelector<HTMLElement>(`.youtube-feed [data-focus-id="${CSS.escape('youtube:' + initialVideoId)}"]`);
    if (!target) return;
    setScrolledVideo(true);
    target.scrollIntoView({ block: 'center', inline: 'nearest' });
    target.focus({ preventScroll: true });
  }, [initialVideoId, scrolledVideo, filtered, list]);
  function selectChannel(next?: YouTubeChannel) {
    setChannel(next); setSearch(''); setSearchOpen(false); setQuery(''); setActionError('');
  }
  const searchVisible = !isMobile || searchOpen || search.length > 0;
  const closeSearch = () => {
    setSearch('');
    if (query) setQuery('');
    setSearchOpen(false);
    requestAnimationFrame(() => searchButtonRef.current?.focus());
  };
  function openVideo(video: YouTubeVideo) {
    if (launching.current) return;
    launching.current = true;
    setActionError('');
    void launchYouTubeVideo(api, bridge, grant, video)
      .then(() => videos.fetchPage(), e => setActionError(message(e)))
      .finally(() => { launching.current = false; });
  }
  async function channelAction(channel: YouTubeChannel, action: 'tracking' | 'watched' | 'favorite', latest = latestUpload) {
    if (channelBusy) return;
    setChannelBusy(true); setActionError('');
    try {
      if (action === 'favorite') {
        await api.setYouTubeChannelFavorite(channel.id, !channel.favorite);
        setChannel(old => old?.id === channel.id ? { ...old, favorite: !channel.favorite } : old);
      } else if (action === 'watched') {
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
    finally { setChannelBusy(false); }
  }
  return <>
    <Heading title="YouTube" browseToolbar="results">{connected && <>
      <div className="browse-actions" role="group" aria-label="Video controls">
        <IconButton label={refreshing ? 'Refreshing…' : 'Refresh'} aria-busy={refreshing} disabled={refreshing} onClick={() => { void subs.fetchPage(false, true); void videos.fetchPage(false, true); }}><RefreshCw /></IconButton>
        <IconButton label="List view" aria-pressed={list} onClick={() => updatePrefs({ list: true })}><List /></IconButton>
        <IconButton label="Grid view" aria-pressed={!list} onClick={() => updatePrefs({ list: false })}><Grid2X2 /></IconButton>
        <BrowseOrderControls kind="youtube" sort={sort} pinFavorites={pinFavorites} favoritesOnly={favoritesOnly} hidePin={!!channel} iconOnly={isMobile}
          changeSort={sort => updatePrefs({ sort })} changePin={pinFavorites => updatePrefs({ pinFavorites })} />
        {!channel && (isMobile
          ? <IconButton label="Unwatched only" aria-pressed={unwatchedOnly} onClick={() => setUnwatchedOnly(value => !value)}><EyeOff /></IconButton>
          : <Button aria-pressed={unwatchedOnly} primary={unwatchedOnly} onClick={() => setUnwatchedOnly(value => !value)}>Unwatched only</Button>)}
        {isMobile && <IconButton ref={searchButtonRef} label={searchVisible ? 'Hide search' : 'Search videos'}
          aria-expanded={searchVisible} aria-pressed={searchVisible} onClick={() => { if (searchVisible) closeSearch(); else setSearchOpen(true); }}><Search /></IconButton>}
      </div>
      {searchVisible && <form className="browse-search-form" onSubmit={e => { e.preventDefault(); setQuery(channel ? search.trim() : ''); }}>
        <Filter label="Search videos..." value={search} autoFocus={isMobile && searchOpen} onClose={isMobile ? closeSearch : undefined}
          change={value => { setSearch(value); if (!value.trim() && query) setQuery(''); }} />
      </form>}
    </>}</Heading>
    {actionError && <p role="alert">{actionError}</p>}
    {status.error && <p role="alert">{status.error} <Button onClick={() => void status.refresh()}>Retry</Button></p>}
    {!status.value ? (!status.error && <p role="status">Checking YouTube account…</p>) : !connected ?
      <section className="panel connection-empty"><h2>Connect YouTube</h2>
        <p>{status.value.configured ? 'Connect a Google account to load subscriptions for this profile.' : 'YouTube must be configured on the server.'}</p>
        <Button primary onClick={settings}>YouTube Settings</Button></section> :
      <div className="browse-layout youtube-browse"><aside className="panel categories subscriptions youtube-subscriptions" data-browse-pane="subscriptions" aria-label="Subscriptions">
        <header><h3>Subscriptions ({totalSubs})</h3></header>
        <Button selectOnFocus primary={!channel && !favoritesOnly} aria-pressed={!channel && !favoritesOnly} aria-label="All subscriptions" onClick={() => { if (!channel && !favoritesOnly) return; setFavoritesOnly(false); selectChannel(); }}><ListVideo size={16}/><strong>All subscriptions</strong><small className="subscription-count">{totalSubs}</small></Button>
        <Button selectOnFocus primary={favoritesOnly} aria-pressed={favoritesOnly} aria-label="Favorites" onClick={() => { if (favoritesOnly) return; setFavoritesOnly(true); selectChannel(); }}><Heart size={16}/><strong>Favorites</strong></Button>
        {[...subs.items].sort((a, b) => pinned(a.favorite, b.favorite) || recent(a.played_at, b.played_at)
          || (fallback === 'updated' ? (dates.get(b.id) ?? '').localeCompare(dates.get(a.id) ?? '') : 0)
          || byName(a.title, b.title)).map(c =>
          <HoldButton selectOnFocus key={c.id} onHold={() => { setActionError(''); setMenuChannel(c); }} data-focus-id={'subscription:' + c.id} primary={channel?.id === c.id && !favoritesOnly} aria-pressed={channel?.id === c.id && !favoritesOnly} aria-label={c.title} title={c.title} onClick={() => { if (channel?.id === c.id && !favoritesOnly) return; setFavoritesOnly(false); selectChannel(c); }}>
            {c.favorite && <Heart size={16} fill="currentColor" className="accent" aria-hidden="true" />}<strong>{c.title}</strong>
            <small className="subscription-count" title={c.video_count == null ? 'Video count unavailable' : 'Public videos'} aria-label={c.video_count == null ? 'Video count unavailable' : c.video_count.toLocaleString() + ' public videos'}>{c.video_count == null ? '—' : c.video_count.toLocaleString()}</small>
          </HoldButton>)}
        {subs.refreshing && <p role="status">Loading subscriptions… You can continue browsing.</p>}{subs.error && <p role="alert">{subs.error}{subs.items.length > 0 && ' Showing previously loaded subscriptions.'}</p>}
        {subs.next && <BrowseLoadMarker shown={subs.items.length} loadMore={() => void subs.fetchPage(true)} />}
        {subs.error && <Button onClick={() => void subs.fetchPage()}>Retry subscriptions</Button>}
      </aside><section className="youtube-feed" data-browse-pane="results" aria-label="YouTube videos">
        {!currentChannel && <div className="youtube-feed-heading"><div className="youtube-feed-label"><h3>{favoritesOnly ? 'Favorites' : 'All subscriptions'}</h3><small>Latest upload per channel · Newest first</small></div></div>}
        {currentChannel && <div className="youtube-feed-heading">
          <div className="youtube-feed-label"><h3>{currentChannel.title}{currentChannel.video_count != null && !query ? ' (' + currentChannel.video_count.toLocaleString() + ')' : ''}</h3>
            <small>{query ? 'YouTube search results' : 'Channel uploads'}</small>
          </div>
          <div className="youtube-channel-actions" data-tv-color-scope data-browse-toolbar="results" role="group" aria-label="Channel actions">
            <IconButton data-tv-color="yellow" className={`favorite detail-icon-action ${currentChannel.favorite ? 'is-favorite' : ''}`} label={currentChannel.favorite ? 'Remove channel from favorites' : 'Add channel to favorites'} aria-pressed={!!currentChannel.favorite} disabled={channelBusy} onClick={() => void channelAction(currentChannel, 'favorite')}><Heart fill={currentChannel.favorite ? 'currentColor' : 'none'} /></IconButton>
            <IconButton data-tv-color="green" className={`detail-icon-action ${latestUpload?.watched ? 'selected' : ''}`} label={latestUpload?.watched ? 'Mark latest unwatched' : 'Mark latest watched'} aria-pressed={!!latestUpload?.watched} disabled={channelBusy || uploads.refreshing || !latestUpload} onClick={() => void channelAction(currentChannel, 'watched')}>{latestUpload?.watched ? <Eye /> : <EyeOff />}</IconButton>
            <IconButton data-focus-id="youtube-watch-next" className={`detail-icon-action ${currentChannel.watch_next_tracked ? 'selected' : ''}`}
              label={currentChannel.watch_next_tracked ? 'Remove from Watch Next' : 'Add to Watch Next'}
              aria-pressed={!!currentChannel.watch_next_tracked} aria-disabled={channelBusy} aria-busy={channelBusy}
              onClick={() => void channelAction(currentChannel, 'tracking')}><WatchNextGlyph /></IconButton>
          </div>
        </div>}
        {videos.refreshing && <p role="status">Loading videos… You can continue browsing.</p>}
        {videos.error && <p role="alert">{videos.error}{videos.items.length > 0 && ' Showing previously loaded videos.'} <Button onClick={() => void videos.fetchPage(!!videos.next)}>Retry videos</Button></p>}
        {videos.partial && <p role="status">Some channel uploads could not be loaded. Refresh to retry.</p>}
        {filtered.length ? list ? <div className="list-results">{filtered.map(v => <Row key={v.id} focusId={'youtube:' + v.id} title={v.title} detail={v.channel + (v.watched ? ' · Watched' : '')}
          leading={<RowArtwork src={v.artwork ? (bridge.platform === 'android' ? '/artwork?' + new URLSearchParams({ grant: grant.id, url: v.artwork }) : v.artwork) : undefined} kind="video" />}
          open={() => openVideo(v)} remoteInfo={() => setSelected(v)} onHold={() => setSelected(v)} />)}</div>
        : <div className="poster-grid video-grid">{filtered.map(v => <Card key={v.id} item={{
          id: 'youtube:' + v.id, title: v.title, category: v.channel, kind: 'YouTube', color: '#374958',
          meta: v.channel, artwork: v.artwork ? (bridge.platform === 'android' ? '/artwork?' + new URLSearchParams({ grant: grant.id, url: v.artwork }) : v.artwork) : undefined,
        }} open={() => openVideo(v)} remoteInfo={() => setSelected(v)} onHold={() => setSelected(v)} watched={!!v.watched} caption={v.watched ? v.channel + ' · Watched' : v.channel} />)}</div> : !videos.loading && !videos.error && <Empty>No videos found</Empty>}
        {videos.next && !videos.error && <BrowseLoadMarker shown={videos.items.length} batchSize={videos.pageSize ?? 50} busy={videos.refreshing} loadMore={() => void videos.fetchPage(true)} />}
      </section></div>}
    {menuChannel && connected && <ActionDialog title={menuChannel.title} subtitle="YouTube subscription"
      busy={channelBusy} error={actionError || menuUploads.error} close={() => setMenuChannel(undefined)} actions={[
        { label: menuChannel.favorite ? 'Remove channel from favorites' : 'Add channel to favorites', primary: true, remoteColor: 'yellow',
          run: () => void channelAction(menuChannel, 'favorite') },
        { label: menuLatest?.watched ? 'Mark latest unwatched' : 'Mark latest watched', remoteColor: 'green',
          disabled: !menuLatest || menuLatest.channel_id !== menuChannel.id || (menuChannel.id === channel?.id ? uploads.refreshing : menuUploads.refreshing),
          run: () => void channelAction(menuChannel, 'watched', menuLatest) },
        { label: menuChannel.watch_next_tracked ? 'Remove from Watch Next' : 'Add to Watch Next',
          run: () => void channelAction(menuChannel, 'tracking') },
      ]} />}
    {selected && connected && <VideoDetails key={selected.id}
      startFrom={channel && !favoritesOnly && selected.channel_id === channel.id ? async () => {
        await api.changeYouTubeWatchNext(channel.id, 'startfrom', selected.id);
        subs.updateItem(channel.id, { watch_next_tracked: true });
        setChannel(old => old?.id === channel.id ? { ...old, watch_next_tracked: true } : old);
        refresh();
      } : undefined} api={api} bridge={bridge} grant={grant} video={selected} close={() => setSelected(undefined)} queueChanged={() => void videos.fetchPage()} />}
  </>;
}

export function VideoDetails({ api, bridge, grant, video, close, queued = false, queueChanged, onGoToVideo, startFrom }: Props & {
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
      await launchYouTubeVideo(api, bridge, grant, video);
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
