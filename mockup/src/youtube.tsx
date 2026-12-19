import { useLayoutEffect, useRef, useState } from 'react';
import { Eye, EyeOff, Grid2X2, Heart, List, ListVideo, RefreshCw, Search, Smartphone } from 'lucide-react';
import { BrowseOrderControls, useBrowsePreferences } from './browse-order';
import { subscriptions, videos } from './catalog';
import { matches, useSession } from './session';
import { Tabs, isTvLayout, browsePageSize, ActionDialog, Card, Row, HoldButton, Button, Empty, Filter, Heading, BrowseLoadMarker, IconButton, useIsMobile, WatchNextGlyph } from './ui';

const collections = [
  { title: 'Liked videos', items: videos.slice(0, 5) },
  { title: 'Science lectures', items: [videos[3], videos[1], videos[6]] },
  { title: 'Design', items: [videos[4], videos[0]] },
];

export function YouTube() {
  const isTv = isTvLayout();
  const isMobile = useIsMobile();
  const { route, go, state, profile, updateProfile, setModal } = useSession();
  const [menu, setMenu] = useState<string>();
  const [video, setVideo] = useState<typeof videos[number]>();
  const playlists = route[1] === 'playlists';
  const channel = playlists ? '' : route[1] ?? '';
  const selection = playlists ? route[2] : undefined;
  const playlist = collections.find(item => item.title === selection);
  const saved = profile.playlistFavorites ?? [];
  const favorite = !!playlist && saved.includes(playlist.title);
  function choosePlaylist(name?: string) {
    setText(''); setSearchOpen(false); setPageSize(browsePageSize);
    go(name ? 'youtube/playlists/' + name : 'youtube/playlists');
  }
  const targetVideo = playlists ? '' : route[2] ?? '';
  const scrolledVideoRef = useRef(false);
  function channelActions(name: string) {
    const latest = videos.find(item => item.category === name);
    const watched = !!latest && profile.progress[latest.id] >= 1;
    const hidden = (profile.youtubeHiddenChannels ?? []).includes(name);
    const favorite = profile.channelFavorites.includes(name);
    return { latest, watched, hidden, favorite,
      toggleFavorite: () => updateProfile(p => ({ ...p, channelFavorites: favorite ? p.channelFavorites.filter(id => id !== name) : [...p.channelFavorites, name] })),
      toggleWatched: () => latest && toggleVideo(latest.id, watched),
      toggleNext: () => updateProfile(p => ({ ...p, youtubeHiddenChannels: hidden
        ? (p.youtubeHiddenChannels ?? []).filter(id => id !== name) : [...(p.youtubeHiddenChannels ?? []), name] })),
    };
  }
  function toggleVideo(id: string, watched: boolean) {
    updateProfile(p => ({ ...p, progress: { ...p.progress, [id]: watched ? 0 : 1 },
      history: watched ? p.history.filter(entry => entry !== id) : [...new Set([id, ...p.history])] }));
  }
  const actions = channelActions(channel);
  const { latest, watched, hidden, favorite: channelFavorite } = actions;
  const popup = channelActions(menu ?? '');
  const run = (action: () => void) => () => { setMenu(undefined); action(); };
  function startFrom(target: typeof videos[number]) {
    const uploads = videos.filter(v => v.category === target.category);
    const index = uploads.indexOf(target);
    updateProfile(p => {
      const progress = { ...p.progress };
      uploads.forEach((row, i) => { progress[row.id] = i > index ? 1 : 0; });
      return { ...p, progress, youtubeStarts: { ...p.youtubeStarts, [target.category]: target.id },
        youtubeHiddenChannels: (p.youtubeHiddenChannels ?? []).filter(id => id !== target.category),
        history: [...uploads.slice(index + 1).map(v => v.id), ...p.history.filter(id => !uploads.some(v => v.id === id))] };
    });
    setVideo(undefined);
  }
  const favorites = subscriptions.filter(name => profile.channelFavorites.includes(name));
  const aggregate = !channel || channel === 'Favorites';
  const [unwatchedOnly, setUnwatchedOnly] = useState(false);
  const [text, setText] = useState('');
  const [searchOpen, setSearchOpen] = useState(false);
  const searchButtonRef = useRef<HTMLButtonElement>(null);
  const [{ sort, fallback, list, pinFavorites }, updatePrefs] = useBrowsePreferences(`media-hub-mockup-browse:${state.active}:youtube`, 'youtube');
  const order = sort === 'recent' ? fallback : sort;
  const [refreshing, setRefreshing] = useState(false);
  const [pageSize, setPageSize] = useState(browsePageSize);
  const pinned = (a: boolean, b: boolean) => pinFavorites ? Number(b) - Number(a) : 0;
  const videoRank = (id: string) => profile.history.includes(id) ? profile.history.indexOf(id) : profile.history.length;
  const channelRank = (name: string) => {
    const ranks = videos.filter(item => item.category === name)
      .map(item => profile.history.indexOf(item.id)).filter(rank => rank >= 0);
    return ranks.length ? Math.min(...ranks) : profile.history.length;
  };
  const latestIndex = (name: string) => {
    const index = videos.findIndex(item => item.category === name);
    return index < 0 ? videos.length : index;
  };
  const byName = (a: string, b: string) => a.localeCompare(b) * (order === 'name_desc' ? -1 : 1);
  const source = aggregate
    ? videos.filter((item, index) => subscriptions.includes(item.category) && videos.findIndex(v => v.category === item.category) === index && (channel !== 'Favorites' || favorites.includes(item.category)))
    : videos.filter(item => item.category === channel);
  const cards = collections.filter(item => matches(item.title, text) && (selection !== 'Favorites' || saved.includes(item.title)));
  const filtered = playlists ? (playlist?.items ?? []).map((item, index) => ({ ...item, title: (index + 1) + '. ' + item.title }))
    .filter(item => matches(item.title + ' ' + item.category, text)) : source.filter(item => matches(item.title + ' ' + item.category, text) && (!aggregate || !unwatchedOnly || (profile.progress[item.id] ?? 0) < 1))
    .sort((a, b) => (aggregate
      ? pinned(favorites.includes(a.category), favorites.includes(b.category)) || (sort === 'recent' ? channelRank(a.category) - channelRank(b.category) : 0)
      : (sort === 'recent' ? videoRank(a.id) - videoRank(b.id) : 0))
      || (order === 'updated' ? videos.indexOf(a) - videos.indexOf(b) : byName(a.title, b.title)));
  useLayoutEffect(() => {
    if (!targetVideo || scrolledVideoRef.current || !filtered.some(item => item.id === targetVideo)) return;
    const node = document.querySelector<HTMLElement>(`.youtube-feed [data-focus-id="${CSS.escape(targetVideo)}"]`);
    if (!node) return;
    scrolledVideoRef.current = true;
    node.scrollIntoView({ block: 'center', inline: 'nearest' });
    node.focus({ preventScroll: true });
  }, [targetVideo, filtered, list]);
  const searchLabel = playlists && !playlist ? 'Search playlists' : 'Search videos';
  const searchVisible = isTv || searchOpen || text.length > 0;
  const closeSearch = () => {
    setText('');
    setPageSize(browsePageSize);
    setSearchOpen(false);
    requestAnimationFrame(() => searchButtonRef.current?.focus());
  };
  return <><Heading title="YouTube" browseToolbar="results">{state.google && <>
    <div className="browse-actions" role="group" aria-label="Video controls">
      <IconButton label={refreshing ? 'Refreshing…' : 'Refresh'} aria-busy={refreshing} onClick={() => { setRefreshing(true); window.setTimeout(() => setRefreshing(false), 650); }}><RefreshCw /></IconButton>
      <IconButton label="List view" aria-pressed={list} onClick={() => updatePrefs({ list: true })}><List /></IconButton>
      <IconButton label="Grid view" aria-pressed={!list} onClick={() => updatePrefs({ list: false })}><Grid2X2 /></IconButton>
      {!playlists && <BrowseOrderControls kind="youtube" sort={sort} pinFavorites={pinFavorites} favoritesOnly={channel === 'Favorites'} hidePin={!aggregate} iconOnly={!isTv}
        changeSort={value => { updatePrefs({ sort: value }); setPageSize(browsePageSize); }}
        changePin={value => { updatePrefs({ pinFavorites: value }); setPageSize(browsePageSize); }} />}
      {!playlists && aggregate && (!isTv
        ? <IconButton label="Unwatched only" aria-pressed={unwatchedOnly} onClick={() => { setUnwatchedOnly(value => !value); setPageSize(browsePageSize); }}><EyeOff /></IconButton>
        : <Button primary={unwatchedOnly} aria-pressed={unwatchedOnly} onClick={() => { setUnwatchedOnly(value => !value); setPageSize(browsePageSize); }}>Unwatched only</Button>)}
      {!isTv && (isMobile || !searchVisible) && <IconButton ref={searchButtonRef} label={searchVisible ? 'Hide search' : searchLabel}
        aria-expanded={searchVisible} aria-pressed={searchVisible} onClick={() => { if (searchVisible) closeSearch(); else setSearchOpen(true); }}><Search /></IconButton>}
    </div>
    {searchVisible && <Filter label={searchLabel + "..."} value={text} autoFocus={!isTv && searchOpen} onClose={!isTv ? closeSearch : undefined}
      change={value => { setText(value); setPageSize(browsePageSize); }} />}
  </>}</Heading>
    {!state.google ? <section className="panel connection-empty"><h2>Connect YouTube</h2><p>Sign in with one Google account to load your subscriptions.</p><Button primary onClick={() => setModal({ type: 'google' })}>Connect Google</Button></section> :
      <div className="browse-layout youtube-browse">
        <aside className="panel categories subscriptions youtube-subscriptions" data-browse-pane="subscriptions">
          <header className="youtube-tabs" data-browse-toolbar="subscriptions">
            <Tabs options={['Subscriptions', 'Playlists']} value={playlists ? 'Playlists' : 'Subscriptions'} forceDropdownOnMobile label="YouTube library"
              change={value => { setText(''); setSearchOpen(false); go(value === 'Playlists' ? 'youtube/playlists' : 'youtube'); }} />
          </header>
        {playlists ? [undefined, 'Favorites', ...collections.map(item => item.title)].map(name =>
          <Button key={name ?? 'all'} selectOnFocus primary={selection === name} aria-pressed={selection === name} onClick={() => choosePlaylist(name)}>
            {!name ? <ListVideo size={16}/> : name === 'Favorites' || saved.includes(name) ? <Heart size={16}/> : null}
            <strong>{name ?? 'All playlists'}</strong><small>{name ? collections.find(item => item.title === name)?.items.length : collections.length}</small>
          </Button>) : ['', 'Favorites', ...[...subscriptions].sort((a, b) => pinned(favorites.includes(a), favorites.includes(b))
          || (sort === 'recent' ? channelRank(a) - channelRank(b) : 0)
          || (order === 'updated' ? latestIndex(a) - latestIndex(b) : 0)
          || byName(a, b))].map(name => <HoldButton selectOnFocus key={name} onHold={name && name !== 'Favorites' ? () => setMenu(name) : undefined} primary={channel === name} aria-pressed={channel === name} onClick={() => { if (channel === name) return; setText(''); setSearchOpen(false); setPageSize(browsePageSize); go(name ? `youtube/${name}` : 'youtube'); }}>
            {name === '' ? <ListVideo size={16} /> : name === 'Favorites' ? <Heart size={16} /> : favorites.includes(name) ? <Heart className="accent" fill="currentColor" size={16} aria-hidden="true" /> : null}<strong>{name || 'All subscriptions'}</strong><small className="subscription-count">{name === 'Favorites' ? favorites.length : name ? ({ Veritasium: 3, 'Technology Connections': 2, 'Linus Tech Tips': 5, 'Marques Brownlee': 1, '3Blue1Brown': 1, 'Smarter Every Day': 2, Computerphile: 4, 'Tom Scott': 0 } as Record<string, number>)[name] : 42}</small>
        </HoldButton>)}</aside>
        <section className="youtube-feed" data-browse-pane="results" aria-label="YouTube videos">
        {playlists && <div className="youtube-feed-heading">
          <div className="youtube-feed-label"><h3>{selection ?? 'All playlists'}</h3><small>{playlist ? 'Playlist order' : 'Liked videos and playlists you created'}</small></div>
          {playlist && <div className="youtube-channel-actions" data-browse-toolbar="results">
            <IconButton className={`favorite detail-icon-action ${favorite ? 'is-favorite' : ''}`} aria-pressed={favorite}
              label={favorite ? 'Remove playlist from favorites' : 'Add playlist to favorites'}
              onClick={() => updateProfile(p => ({ ...p, playlistFavorites: favorite ? saved.filter(name => name !== playlist.title) : [...saved, playlist.title] }))}>
              <Heart fill={favorite ? 'currentColor' : 'none'}/>
            </IconButton>
          </div>}
        </div>}
        {!playlists && aggregate && <div className="youtube-feed-heading"><div className="youtube-feed-label"><h3>{channel === 'Favorites' ? 'Favorites' : 'All subscriptions'}</h3><small>Latest upload per channel · Newest first</small></div></div>}
        {!aggregate && <div className="youtube-feed-heading"><div className="youtube-feed-label"><h3>{channel}</h3><small>Channel uploads</small>{hidden && <small className="youtube-next-status">Hidden from Watch Next</small>}</div>
          <div className="youtube-channel-actions" data-browse-toolbar="results" role="group" aria-label="Channel actions">
            <IconButton className={`favorite detail-icon-action ${channelFavorite ? 'is-favorite' : ''}`} label={channelFavorite ? 'Remove channel from favorites' : 'Add channel to favorites'} aria-pressed={channelFavorite} onClick={actions.toggleFavorite}><Heart fill={channelFavorite ? 'currentColor' : 'none'} /></IconButton>
            <IconButton className={`detail-icon-action ${watched ? 'selected' : ''}`} label={watched ? 'Mark latest unwatched' : 'Mark latest watched'} aria-pressed={watched} disabled={!latest} onClick={actions.toggleWatched}>{watched ? <Eye /> : <EyeOff />}</IconButton>
            <IconButton className="detail-icon-action" label={hidden ? 'Add to Watch Next' : 'Remove from Watch Next'} onClick={actions.toggleNext}><WatchNextGlyph /></IconButton>
          </div></div>}
        {playlists && !playlist ? <div className={list ? 'list-results' : 'poster-grid video-grid'}>
          {cards.map(({title, items}) => {
            const open = () => choosePlaylist(title);
            const detail = items.length + ' videos';
            return list ? <Row key={title} title={title} detail={detail} open={open} />
              : <Card key={title} item={{...items[0], id: 'playlist:' + title, title, meta: detail}} caption={detail} open={open} />;
          })}
          {!cards.length && <Empty>No playlists found</Empty>}
        </div> : filtered.length ? list ? filtered.slice(0, pageSize).map(item => <Row key={item.id} title={item.title}
          detail={`${item.category} · ${item.meta}${profile.progress[item.id] >= 1 ? ' · Watched' : ''}`}
          open={() => go(`youtube-player/${item.id}`)} onHold={() => setVideo(item)} />)
          : <div className="poster-grid video-grid">{filtered.slice(0, pageSize).map(item => <Card key={item.id} item={item}
            open={() => go(`youtube-player/${item.id}`)} onHold={() => setVideo(item)} watched={profile.progress[item.id] >= 1}
            caption={`${item.category} · ${item.meta}${profile.progress[item.id] >= 1 ? ' · Watched' : ''}`} />)}</div> : <Empty />}
        {menu && <ActionDialog title={menu} subtitle="YouTube subscription" close={() => setMenu(undefined)} actions={[
          { label: popup.favorite ? 'Remove channel from favorites' : 'Add channel to favorites', run: run(popup.toggleFavorite) },
          { label: popup.watched ? 'Mark latest unwatched' : 'Mark latest watched', disabled: !popup.latest, run: run(popup.toggleWatched) },
          { label: popup.hidden ? 'Add to Watch Next' : 'Remove from Watch Next', run: run(popup.toggleNext) },
        ]} />}
        {video && <ActionDialog title={video.title} subtitle={video.category} close={() => setVideo(undefined)} actions={[
          { label: 'Play on YouTube', run: () => { setVideo(undefined); go(`youtube-player/${video.id}`); } },
          { label: profile.progress[video.id] >= 1 ? 'Mark as unwatched' : 'Mark as watched', run: () => toggleVideo(video.id, profile.progress[video.id] >= 1) },
          ...(!aggregate && video.category === channel ? [{ label: 'Watch from this video', run: () => startFrom(video) }] : []),
        ]} />}
        <BrowseLoadMarker shown={pageSize} total={filtered.length} batchSize={browsePageSize} loadMore={() => setPageSize(current => current + browsePageSize)} />
        </section>
      </div>}
  </>;
}

export function Pair() {
  const { state, setState, go } = useSession();
  return <><Heading title="YouTube / Link with TV code" back={() => go('youtube')} />
    <div className="pair-layout"><section className="panel pair-main"><h2>Watch on your TV</h2><p className="muted">Use the YouTube app on your phone as a remote.</p>
      <ol><li>Open YouTube on your phone.</li><li>Go to Settings → Watch on TV.</li><li>Choose Enter TV code and enter the code below.</li></ol>
      <div className="code-box"><small>EXAMPLE TV CODE</small><strong>{state.code}</strong><small>{state.paired ? 'Phone is connected' : 'Waiting for phone to connect...'}</small></div>
      <p>TV name: Living Room TV</p><p className="muted">Pairing is separate from your Google subscription account.</p>
      <footer><Button onClick={() => setState(current => ({ ...current, paired: false, code: Array.from({ length: 4 }, () => Math.floor(100 + Math.random() * 900)).join(' ') }))}>Regenerate code</Button><Button primary onClick={() => go('youtube')}>Done</Button></footer>
    </section><aside className="panel linked"><h3>Linked devices</h3><p className="muted">{state.paired ? 'Demo phone · Connected' : 'No phones connected'}</p><p className="muted">Paired phones can control playback<br />and add videos to the TV queue.</p><hr />
      <h4>Connection status</h4><p className={state.paired ? 'good' : 'accent'}>● {state.paired ? 'Connected' : 'Waiting for pairing'}</p>
      <Button className="pair-action" onClick={() => setState(current => ({ ...current, paired: !current.paired }))}><Smartphone />{state.paired ? 'Disconnect phone' : 'Simulate phone pairing'}</Button>
      {state.paired && <Button onClick={() => go('youtube-player/light')}>Play phone queue</Button>}
    </aside></div>
  </>;
}
