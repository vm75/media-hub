import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { BrowseOrderControls, useBrowsePreferences, type BrowsePreferences } from './browse-order';
import { Check, Clapperboard, Clock, Eye, EyeOff, Film, Grid2X2, Heart, List, ListVideo, Play, RefreshCw, Search, Settings, Tv } from 'lucide-react';
import { adjacentEpisode, channels, clock, episodes, getMedia, groups, media, movies, recentChannels, series, titleDetails, videos, type Media, type Section } from './catalog';
import { matches, useSession } from './session';
import { ActionDialog, Artwork, browsePageSize, Button, Card, Dialog, DownloadGlyph, Empty, Favorite, FavoriteIndicator, Filter, Heading, IconButton, Row, Shelf, BrowseLoadMarker, Tabs, useHoldAction, useIsMobile, WatchNextGlyph } from './ui';

const defaultWatchNext = ['westworld', 'calculus', 'succession', 'mandalorian', 'slow', 'expanse', 'thrones'];

export function useCards() {
  const { open, favorite, profile, start } = useSession();
  return (item: Media, options: { onPlay?: () => void; favorite?: boolean; caption?: string | null; progress?: number; play?: boolean; watched?: boolean; menu?: 'favorite' | 'recent' | 'continue' | 'next'; episode?: string } = {}) =>
    options.favorite || options.menu ? <BrowseCard key={item.id} item={item} open={options.onPlay ?? (() => options.play ? start(item, options.episode) : open(item))}
      active={profile.favorites.includes(item.id)} favorite={() => favorite(item.id)} caption={options.caption} progress={options.progress} watched={options.watched} menu={options.menu} episode={options.episode} showFavoriteIndicator={!!options.favorite} />
      : <Card key={item.id} item={item} open={options.onPlay ?? (() => options.play ? start(item, options.episode) : open(item))}
        active={item.kind !== 'YouTube' && profile.favorites.includes(item.id)} favorite={options.favorite && item.kind !== 'YouTube' ? () => favorite(item.id) : undefined}
        caption={options.caption} progress={options.progress} watched={options.watched} />;
}

function BrowseCard({ item, open, active, favorite, caption, progress, watched, menu, episode, showFavoriteIndicator }: {
  item: Media; open: () => void; active: boolean; favorite: () => void; caption?: string | null; progress?: number; watched?: boolean; menu?: 'favorite' | 'recent' | 'continue' | 'next'; episode?: string; showFavoriteIndicator: boolean;
}) {
  const [openMenu, setOpenMenu] = useState(false);
  const { profile, updateProfile, go } = useSession();
  const close = () => setOpenMenu(false);
  const goToActions = () => {
    if (item.kind === 'Movies') return [{ label: 'Go to movie', run: () => { close(); go(`movies/${item.id}`); } }];
    if (item.kind === 'TV Series') return [{ label: 'Go to episode', run: () => {
      const match = episode ? /S(\d+)\s*E(\d+)/i.exec(episode) : null;
      close();
      go(match ? `series/${item.id}/${match[1]}/${match[2]}` : `series/${item.id}`);
    } }];
    if (item.kind === 'YouTube') return [{ label: 'Go to video', run: () => { close(); go(`youtube/${encodeURIComponent(item.category)}/${encodeURIComponent(item.id)}`); } }];
    return [];
  };
  function markNextWatched() {
    if (item.kind !== 'TV Series') {
      updateProfile(current => ({ ...current, progress: { ...current.progress, [item.id]: 1 }, history: item.kind === 'YouTube' ? [...new Set([item.id, ...current.history])] : current.history }));
      close();
      return;
    }
    const count = Number.parseInt(item.meta) || 1;
    const ids = Array.from({ length: count }, (_, index) => {
      const season = index + 1;
      const length = item.id === 'stranger' && season === 3 ? episodes.length : season % 2 ? 8 : 9;
      return Array.from({ length }, (_, episodeIndex) => `${item.id}-s${season}e${episodeIndex + 1}`);
    }).flat();
    const current = profile.progress;
    const next = ids.find(id => (current[id] ?? (current[item.id] === 1 ? 1 : 0)) < 1);
    if (next) updateProfile(value => ({ ...value, progress: { ...value.progress, [next]: 1 } }));
    close();
  }
  const actions = [
    ...(menu === 'recent' ? [{ label: 'Remove from Recently Opened Channels', run: () => { updateProfile(current => ({ ...current, recentChannels: (current.recentChannels ?? (current.name === 'Personal' ? recentChannels : [])).filter(id => id !== item.id) })); close(); } }] : []),
    ...(menu === 'continue' ? [
      { label: 'Mark as watched', primary: true, run: () => { updateProfile(current => ({ ...current, progress: { ...current.progress, [item.id]: 1 }, dismissedContinue: (current.dismissedContinue ?? []).filter(id => id !== item.id) })); close(); } },
      ...goToActions(),
      { label: 'Remove from Continue Watching', run: () => { updateProfile(current => ({ ...current, dismissedContinue: [...new Set([...(current.dismissedContinue ?? []), item.id])] })); close(); } },
    ] : []),
    ...(menu === 'next' ? [
      { label: item.kind === 'TV Series' ? 'Mark next episode watched' : item.kind === 'YouTube' ? 'Mark latest watched' : 'Mark as watched', primary: true, run: markNextWatched },
      ...goToActions(),
      { label: 'Remove from Watch Next', run: () => { updateProfile(current => item.kind === 'YouTube' ? ({ ...current, youtubeHiddenChannels: [...new Set([...(current.youtubeHiddenChannels ?? []), item.category])] }) : ({ ...current, watchNext: (current.watchNext ?? (current.name === 'Personal' ? defaultWatchNext : [])).filter(id => id !== item.id) })); close(); } },
    ] : []),
    ...(item.kind === 'YouTube' ? [] : [{ label: active ? 'Remove from favourites' : 'Add to favourites', primary: menu !== 'continue' && menu !== 'next', run: () => { favorite(); close(); } }]),
    ...(!menu && profile.watchNext?.includes(item.id) ? [{ label: 'Remove from Watch Next', run: () => { updateProfile(current => ({ ...current, watchNext: (current.watchNext ?? []).filter(id => id !== item.id) })); close(); } }] : []),
  ];
  const mediaLabel = item.kind === 'Movies' ? 'Movie' : item.kind === 'YouTube' ? 'YouTube' : item.kind === 'Live TV' ? 'Live TV' : 'TV show';
  const subtitle = menu === 'continue' ? `${mediaLabel} · Continue Watching`
    : menu === 'next' ? `${mediaLabel} · Watch Next`
    : item.kind === 'Live TV' ? 'Live TV · Recently opened'
    : item.kind === 'YouTube' ? `YouTube · ${item.category}` : `${item.kind === 'Movies' ? 'Movie' : 'TV show'}${item.category ? ` · ${item.category}` : ''}`;
  return <><Card item={item} open={open} active={item.kind !== 'YouTube' && active} caption={caption} progress={progress} watched={watched} passiveFavorite={item.kind !== 'YouTube' && showFavoriteIndicator} onHold={() => setOpenMenu(true)} />
    {openMenu && (!menu && (item.kind === 'Movies' || item.kind === 'TV Series')
      ? <Details item={item} closeMenu={close} />
      : <ActionDialog title={item.title} subtitle={subtitle} close={close} actions={actions} />)}</>;
}

export function Home({ finished }: { finished?: string[] }) {
  const { profile, state, visible, go } = useSession();
  const completed = finished && getMedia(finished[1]);
  const series = completed?.kind === 'TV Series' ? completed : undefined;
  const following = series && adjacentEpisode(series, finished?.[2] ?? 'S1 E1', 1);
  const playlist = finished?.[2] === 'playlist' ? finished.slice(3) : undefined;
  const card = useCards();
  const recent = (profile.recentChannels ?? (profile.name === 'Personal' ? recentChannels : [])).map(getMedia).filter(item => item.kind === 'Live TV' && item.category !== 'Adult' && visible(item));
  const resume = [...new Set(['breaking', 'light', 'dune', 'stranger', 'hidden', ...profile.history])];
  const tracked = profile.watchNext ?? (profile.name === 'Personal' ? defaultWatchNext : []);
  const latestUploads = videos.filter(item => {
    if (profile.youtubeHiddenChannels?.includes(item.category)) return false;
    const uploads = videos.filter(v => v.category === item.category);
    const start = profile.youtubeStarts?.[item.category];
    const watched = uploads.findIndex(v => profile.progress[v.id] >= 1);
    const nextIndex = start ? (watched < 0 ? uploads.findIndex(v => v.id === start) : watched - 1) : 0;
    return uploads[nextIndex] === item && (profile.progress[item.id] ?? 0) < 1;
  });
  const preferred = series ? (following ? series.id : undefined) : playlist ? playlist[0]
    : completed?.kind === 'YouTube' ? latestUploads.find(item => item.category === completed.category)?.id : undefined;
  const next = [...new Set([...tracked.filter(id => getMedia(id).kind !== 'YouTube' && id !== series?.id), ...latestUploads.map(item => item.id), ...(preferred ? [preferred] : [])])].map(id => ({ id, episode: id === series?.id ? following ?? '' : ({ westworld: 'S2 E4', succession: 'S3 E5', mandalorian: 'S2 E7', expanse: 'S2 E5', thrones: 'S1 E1' } as Record<string, string>)[id] ?? '' }));
  const dismissed = profile.dismissedContinue ?? [];
  const continuing = resume.map(getMedia).filter(item => visible(item) && !dismissed.includes(item.id) && profile.progress[item.id] > 0 && profile.progress[item.id] < 1 && (item.kind !== 'YouTube' || (state.google && state.includeContinue)));
  useEffect(() => {
    if (!completed) return;
    const frame = requestAnimationFrame(() => {
      const resume = completed.kind === 'Movies' && document.querySelector<HTMLElement>('[aria-label="Continue Watching"] .card-link');
      const cards = document.querySelectorAll<HTMLElement>('[aria-label="Watch Next"] .card-link');
      const target = resume || Array.from(cards).find(card => card.dataset.focusId === preferred) || cards[0];
      target?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [completed, preferred]);
  return <div className="home"><Heading title="Home" />
    <Shelf title="Recently Opened Channels">{recent.length ? recent.map(item => card(item, { menu: 'recent' })) : <Empty>No channels opened yet</Empty>}</Shelf>
    <Shelf title="Continue Watching">{continuing.length ? continuing.map(item => {
      const episodeLabel = ({ breaking: 'S4 E6', stranger: 'S3 E2', dune: '2021' } as Record<string, string>)[item.id];
      return card(item, {
        menu: 'continue', play: true, progress: profile.progress[item.id], episode: item.kind === 'TV Series' ? episodeLabel : undefined,
        caption: `${episodeLabel ?? (item.kind === 'YouTube' ? item.category : item.meta)} · ${Math.round(profile.progress[item.id] * 100)}%${item.kind === 'YouTube' ? ' watched' : ''}`,
      });
    }) : <Empty>No titles in progress</Empty>}</Shelf>
    <Shelf title="Watch Next">{next.map(({ id, episode }) => ({ item: getMedia(id), episode })).filter(({ item }) => visible(item) && (item.kind !== 'YouTube' || (state.google && state.includeNext))).map(({ item, episode }) => card(item, { menu: 'next', play: true,
      onPlay: playlist && item.id === preferred ? () => go(['youtube-player', item.id, 'playlist', ...playlist.slice(1)].join('/')) : undefined, episode: episode || undefined, caption: episode ? `Next: ${episode}` : `${item.category} · New upload` }))}</Shelf>
  </div>;
}

export function Categories({ section, value, change }: { section: Section; value: string; change: (value: string) => void }) {
  const { profile, setModal } = useSession();
  const group = groups[section];
  const count = { 'Live TV': 24, Movies: 58, 'TV Series': 42 }[section];
  const rows: [string, string][] = [[group.all, group.total], ['Favourites', group.favorites], ...[...group.values, ...group.extra].filter(([key]) => !profile.excluded[section].includes(key) && (section !== 'Live TV' || key !== 'Adult' || profile.adultUnlocked))];
  return <aside className="panel categories" data-browse-pane="categories">
    <header><h3>Categories ({count})</h3><IconButton data-list-config label="Edit categories" onClick={() => setModal({ type: 'categories', section })}><Settings /></IconButton></header>
    {rows.map(([label, total]) => <Button selectOnFocus key={label} primary={value === label} aria-pressed={value === label} onClick={() => { if (value !== label) change(label); }}>{label === 'Favourites' ? <Heart size={14} /> : label === group.all ? <ListVideo size={16} /> : null}{label}<small>{total}</small></Button>)}
  </aside>;
}

export function MediaActionRow({ item, detail, open, subtitle }: { item: Media; detail: string; open: () => void; subtitle: string }) {
  const { profile, favorite } = useSession();
  const [show, setShow] = useState(false);
  const active = profile.favorites.includes(item.id);
  if (item.kind === 'YouTube') return <Row title={item.title} detail={detail} open={open} />;
  return <><Row title={item.title} detail={detail} open={open} onHold={() => setShow(true)}
    trailing={<Favorite title={item.title} active={active} action={() => favorite(item.id)} />} />
    {show && (item.kind === 'Movies' || item.kind === 'TV Series' ? <Details item={item} closeMenu={() => setShow(false)} />
      : <ActionDialog title={item.title} subtitle={subtitle} close={() => setShow(false)} actions={[
      { label: active ? 'Remove from favourites' : 'Add to favourites', primary: true, run: () => { favorite(item.id); setShow(false); } },
    ]} />)}</>;
}

export function orderBrowseItems(source: Media[], includes: (item: Media) => boolean, favorites: string[], played: string[], prefs: BrowsePreferences) {
  const { sort, fallback, pinFavorites } = prefs;
  const order = sort === 'recent' ? fallback : sort;
  const rank = (id: string) => played.includes(id) ? played.indexOf(id) : played.length;
  return source.filter(includes).sort((a, b) => {
    if (pinFavorites) {
      const pinned = Number(favorites.includes(b.id)) - Number(favorites.includes(a.id));
      if (pinned) return pinned;
    }
    if (sort === 'recent' && rank(a.id) !== rank(b.id)) return rank(a.id) - rank(b.id);
    if (order === 'channel_number' || order === 'channel_number_desc')
      return (source.indexOf(a) - source.indexOf(b)) * (order === 'channel_number' ? 1 : -1);
    // The fixture has no update timestamps; its supplied order stands in for newest-first.
    if (order === 'updated') return source.indexOf(a) - source.indexOf(b);
    return a.title.localeCompare(b.title) * (order === 'name_desc' ? -1 : 1);
  });
}

export function useBrowse(section: Section) {
  const isMobile = useIsMobile();
  const { state, profile, visible } = useSession();
  const kind = section === 'Live TV' ? 'live' : section === 'Movies' ? 'movie' : 'series';
  const [category, setCategory] = useState(groups[section].all);
  const [query, setQuery] = useState('');
  const [searchOpen, setSearchOpen] = useState(false);
  const searchButtonRef = useRef<HTMLButtonElement>(null);
  const [limit, setLimit] = useState(browsePageSize);
  const [prefs, updatePrefs] = useBrowsePreferences(`media-hub-mockup-browse:${state.active}:${kind}`, kind);
  const { list, sort, fallback, pinFavorites } = prefs;
  const [refreshing, setRefreshing] = useState(false);
  useEffect(() => {
    if (!refreshing) return;
    const timer = window.setTimeout(() => setRefreshing(false), 650);
    return () => window.clearTimeout(timer);
  }, [refreshing]);
  const selected = profile.excluded[section].includes(category) ? groups[section].all : category;
  const includes = (item: Media) => visible(item) && matches(item.title, query) &&
    (selected === groups[section].all || (selected === 'Favourites' ? profile.favorites.includes(item.id) : selected === item.category));
  const source = section === 'Live TV' ? channels : section === 'Movies' ? movies : series;
  const played = section === 'Live TV' ? profile.recentChannels ?? (profile.name === 'Personal' ? recentChannels : []) : profile.history;
  const items = orderBrowseItems(source, includes, profile.favorites, played, prefs);
  const filterLabel = `Filter ${section === 'Live TV' ? 'channels' : section === 'TV Series' ? 'TV shows' : 'movies'}...`;
  const searchLabel = filterLabel.replace(/…|\.\.\./g, '');
  const searchVisible = searchOpen || query.length > 0;
  const closeSearch = () => {
    setQuery('');
    setLimit(browsePageSize);
    setSearchOpen(false);
    requestAnimationFrame(() => searchButtonRef.current?.focus());
  };
  const tools = <>
    <div className="browse-actions" role="group" aria-label="Browse actions">
    <IconButton label={refreshing ? "Refreshing…" : "Refresh"} aria-busy={refreshing} onClick={() => setRefreshing(true)}><RefreshCw /></IconButton>
    <IconButton label="List view" aria-pressed={list} onClick={() => updatePrefs({ list: true })}><List /></IconButton>
    <IconButton label="Grid view" aria-pressed={!list} onClick={() => updatePrefs({ list: false })}><Grid2X2 /></IconButton>
    <BrowseOrderControls kind={kind}
      sort={sort} pinFavorites={pinFavorites} favoritesOnly={selected === 'Favourites'} iconOnly
      changeSort={value => { updatePrefs({ sort: value }); setLimit(browsePageSize); }}
      changePin={value => { updatePrefs({ pinFavorites: value }); setLimit(browsePageSize); }} />
    {(isMobile || !searchVisible) && <IconButton ref={searchButtonRef}
      label={searchVisible ? 'Hide search' : searchLabel} aria-expanded={searchVisible} aria-pressed={searchVisible}
      onClick={() => { if (searchVisible) closeSearch(); else setSearchOpen(true); }}><Search /></IconButton>}</div>
    {searchVisible && <Filter label={filterLabel} value={query} autoFocus={searchOpen} onClose={closeSearch}
      change={value => { setQuery(value); setLimit(browsePageSize); }} />}</>;
  return {
    category: selected,
    setCategory: (value: string) => { setCategory(value); setQuery(''); setSearchOpen(false); setLimit(browsePageSize); },
    items: items.slice(0, limit),
    more: <BrowseLoadMarker key={JSON.stringify([section, selected, query, sort, fallback, pinFavorites])} shown={limit} total={items.length} batchSize={browsePageSize} loadMore={() => setLimit(current => current + browsePageSize)} />,
    list,
    tools,
  };
}

export function Browse({ section }: { section: 'Movies' | 'TV Series' }) {
  const { list, tools, category, setCategory, items, more } = useBrowse(section);
  const { open, profile, favorite } = useSession();
  const card = useCards();
  return <><Heading title={section === 'TV Series' ? 'TV Shows' : section} browseToolbar>{tools}</Heading><div className="browse-layout">
    <Categories section={section} value={category} change={setCategory} />
    <section data-browse-pane="results">
      {items.length ? list ? items.map(item => <MediaActionRow key={item.id} item={item} detail={item.meta} open={() => open(item)} subtitle={`${item.kind === 'Movies' ? 'Movie' : 'TV show'} · ${item.category}`} />)
        : <div className="poster-grid">{items.map(item => {
          const progress = profile.progress[item.id];
          return card(item, {
            favorite: true,
            caption: section === 'Movies' ? null : undefined,
            watched: progress >= 1,
            progress: section === 'Movies' && progress > 0 && progress < 1 ? progress : undefined,
          });
        })}</div> : <Empty />}
      {more}
    </section>
  </div></>;
}

function EpisodePlay({ index, label, current, progress, saved, open, menu }: {
  index: number; label: string; current: boolean; progress: number; saved: boolean; open: () => void; menu: () => void;
}) {
  const handlers = useHoldAction(open, menu);
  const minutes = index === 2 ? 49 : index === 3 ? 52 : 50;
  return <button {...handlers}>
    {index + 1}. {label} <span>· {minutes}m</span>{current && <span className="episode-progress" title="Partially watched"><Clock size={16} aria-label="Partially watched" role="img" /> <small>Resume at {clock(progress * minutes * 60)}</small></span>}{saved && <Check size={13} />}
  </button>;
}

export function Details({ item, closeMenu }: { item: Media; closeMenu?: () => void }) {
  const { route, go, start, favorite, profile, updateProfile, state, download, setModal } = useSession();
  const isMovie = item.kind === 'Movies';
  const count = Number.parseInt(item.meta) || 1;
  const targetSeason = Number(route[2]);
  const targetEpisode = Number(route[3]);
  const [season, setSeason] = useState(() => !isMovie && targetSeason >= 1 && targetSeason <= count ? targetSeason : count);
  const episodeListRef = useRef<HTMLDivElement>(null);
  const scrolledEpisodeRef = useRef(false);
  const [reverseEpisodes, setReverseEpisodes] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [synopsisExpanded, setSynopsisExpanded] = useState(false);
  const [target, setTarget] = useState<{ id: string; season: number; episode: number; label: string }>();
  const closeEpisode = () => { setTarget(undefined); };
  useLayoutEffect(() => {
    if (isMovie || scrolledEpisodeRef.current || !(targetEpisode >= 1) || season !== targetSeason) return;
    const button = episodeListRef.current?.querySelector<HTMLButtonElement>(`[data-episode-id="${item.id}-s${targetSeason}e${targetEpisode}"] button`);
    if (!button) return;
    scrolledEpisodeRef.current = true;
    button.scrollIntoView({ block: 'center', inline: 'nearest' });
    button.focus({ preventScroll: true });
  }, [isMovie, item.id, season, targetSeason, targetEpisode]);
  function episodeIds(seasonNumber: number) {
    const length = item.id === 'stranger' && seasonNumber === 3 ? episodes.length : seasonNumber % 2 ? 8 : 9;
    return Array.from({ length }, (_, index) => `${item.id}-s${seasonNumber}e${index + 1}`);
  }
  const seasonIds = episodeIds(season);
  const seriesEpisodes = Array.from({ length: count }, (_, index) => {
    const seasonNumber = index + 1;
    return episodeIds(seasonNumber).map((id, episodeIndex) => ({ id, season: seasonNumber, episode: episodeIndex + 1 }));
  }).flat();
  const seriesIds = seriesEpisodes.map(entry => entry.id);
  const episodeProgress = (id: string) => profile.progress[id] ?? (item.id === 'stranger' && id === 'stranger-s3e2' ? profile.progress[item.id] : undefined);
  const isWatched = (id: string) => (profile.progress[id] ?? profile.progress[item.id]) === 1;
  const allWatched = seriesIds.length > 0 && seriesIds.every(isWatched);
  const seasonWatched = seasonIds.length > 0 && seasonIds.every(isWatched);
  const incomplete = seriesEpisodes.filter(({ id }) => (episodeProgress(id) ?? 0) > 0 && (episodeProgress(id) ?? 0) < 1);
  const resumeEntry = incomplete[incomplete.length - 1] ?? seriesEpisodes.find(({ id }) => (episodeProgress(id) ?? 0) < 1) ?? seriesEpisodes[0];
  const resumeSeason = resumeEntry?.season ?? 1;
  const resumeEpisode = resumeEntry?.episode ?? 1;
  const watchNext = profile.watchNext ?? [];

  function toggleWatched(ids: string[]) {
    updateProfile(current => {
      const progress = { ...current.progress };
      const wasWatched = (id: string) => (progress[id] ?? progress[item.id]) === 1;
      const next = ids.every(wasWatched) ? 0 : 1;
      const seriesWasWatched = progress[item.id] === 1;
      if (seriesWasWatched) seriesIds.forEach(id => { progress[id] ??= 1; });
      ids.forEach(id => { progress[id] = next; });
      if (seriesIds.every(id => progress[id] === 1)) progress[item.id] = 1;
      else if (seriesWasWatched) progress[item.id] = 0;
      return { ...current, progress };
    });
  }
  const active = profile.favorites.includes(item.id);
  const catalogPath = isMovie ? 'movies' : 'series';
  const details = titleDetails[item.id];
  const year = isMovie ? item.meta : details?.year;
  const information = <section className="title-details" aria-label="Title details">
    {details?.synopsis && <><h3>Synopsis</h3><p id="series-synopsis" className={`synopsis${!isMovie && !synopsisExpanded ? ' synopsis-collapsed' : ''}`}>{details.synopsis}</p>
      {!isMovie && <button className="synopsis-toggle" aria-expanded={synopsisExpanded} aria-controls="series-synopsis" onClick={() => setSynopsisExpanded(value => !value)}>{synopsisExpanded ? 'Show less' : 'Show more'}</button>}</>}
    {(isMovie || synopsisExpanded || !details?.synopsis) && <dl className="credits">
      {year && <><dt>Year</dt><dd>{year}</dd></>}
      {details?.director && <><dt>Director</dt><dd>{details.director}</dd></>}
      {details?.cast && <><dt>Cast</dt><dd>{details.cast}</dd></>}
      {item.id === 'oppenheimer' && <><dt>Audio</dt><dd>English, AC3 5.1</dd><dt>Subtitles</dt><dd>English, Spanish, French</dd></>}
      {!year && !details?.cast && <><dt>Genre</dt><dd>{item.category}</dd></>}
    </dl>}
  </section>;
  const [showInfo, setShowInfo] = useState(false);
  const playLabel = isMovie ? (profile.progress[item.id] > 0 && profile.progress[item.id] < 1 ? 'Resume movie' : 'Play movie') : `Resume S${resumeSeason} E${resumeEpisode}`;
  const playTitle = () => isMovie ? start(item) : start(item, `S${resumeSeason} E${resumeEpisode} · ${item.id === 'stranger' && resumeSeason === 3 ? episodes[resumeEpisode - 1] ?? `Episode ${resumeEpisode}` : `Episode ${resumeEpisode}`}`);
  const downloadLabel = `Download ${isMovie ? 'movie' : 'series'}`;
  const downloadTitle = () => isMovie ? download(item) : setModal({ type: 'download', id: item.id, scope: 'series' });
  const markLabel = isMovie ? (isWatched(item.id) ? 'Mark movie unwatched' : 'Mark movie watched') : (allWatched ? 'Mark series unwatched' : 'Mark series watched');
  const markTitle = () => isMovie ? updateProfile(current => ({ ...current, progress: { ...current.progress, [item.id]: isWatched(item.id) ? 0 : 1 } })) : toggleWatched(seriesIds);
  const tracked = watchNext.includes(item.id);
  const toggleNext = () => updateProfile(current => ({ ...current, watchNext: tracked
    ? watchNext.filter(id => id !== item.id) : [...watchNext, item.id] }));
  if (closeMenu) {
    if (showInfo) return <Dialog className="title-info" title={item.title} close={closeMenu}>
      <div className="title-info-meta">{isMovie ? <Film /> : <Clapperboard />}{isMovie ? 'Movie' : 'TV show'}{year && <span>{year}</span>}</div>
      <div className="title-info-body">
        {details?.synopsis ? <><h3>Synopsis</h3><p>{details.synopsis}</p></> : <p>Synopsis unavailable.</p>}
        {(details?.director || details?.cast) && <dl>
          {details.director && <><dt>Director</dt><dd>{details.director}</dd></>}
          {details.cast && <><dt>Cast</dt><dd>{details.cast}</dd></>}
        </dl>}
      </div>
    </Dialog>;
    const run = (action: () => void) => () => { closeMenu(); action(); };
    return <ActionDialog title={item.title} subtitle={isMovie ? 'Movie' : 'TV show'} close={closeMenu} actions={[
      { label: active ? 'Remove from favourites' : 'Add to favourites', primary: true, run: run(() => favorite(item.id)) },
      { label: isMovie ? playLabel : 'Resume', run: run(playTitle) },
      { label: downloadLabel, run: run(downloadTitle) },
      { label: markLabel, run: run(markTitle) },
      ...(!isMovie ? [{ label: tracked ? 'Remove from Watch Next' : 'Add to Watch Next', run: run(toggleNext) }] : []),
      { label: 'Title information', run: () => setShowInfo(true) },
    ]} />;
  }
  return <><Heading title={item.title} back={() => go(catalogPath)} /><section className={`detail-hero ${isMovie ? 'movie-hero' : ''}`}>
    <Artwork item={item} /><div><h2>{item.title}</h2><p className="muted">{item.id === 'oppenheimer' ? '2023 · 3h 0m · Drama, History' : item.id === 'stranger' ? '2016 · 4 Seasons · Sci-Fi, Drama' : `${isMovie ? item.category : item.meta + ' · ' + item.category}`}</p>
      <div className="actions detail-actions">
        <IconButton autoFocus={isMovie || targetEpisode < 1} className="detail-icon-action" label={playLabel} onClick={playTitle}><Play fill="currentColor" /></IconButton>
        <IconButton data-tv-color="yellow" label={active ? `Remove ${item.title} from favourites` : `Add ${item.title} to favourites`} aria-pressed={active} className={`favorite detail-icon-action ${active ? 'is-favorite' : ''}`} onClick={() => favorite(item.id)}><Heart fill={active ? 'currentColor' : 'none'} /></IconButton>
        <IconButton data-tv-color="red" className="detail-icon-action" label={downloadLabel} onClick={downloadTitle}><DownloadGlyph /></IconButton>
        <IconButton data-tv-color="yellow" className={`detail-icon-action ${isMovie ? (isWatched(item.id) ? 'selected' : '') : (allWatched ? 'selected' : '')}`} label={markLabel} aria-pressed={isMovie ? isWatched(item.id) : allWatched} disabled={!isMovie && !seriesIds.length} onClick={markTitle}>{isMovie ? isWatched(item.id) ? <Eye /> : <EyeOff /> : allWatched ? <Eye /> : <EyeOff />}</IconButton>
        {!isMovie && <IconButton className="detail-icon-action" label={tracked ? `Remove ${item.title} from Watch Next` : `Add ${item.title} to Watch Next`} onClick={toggleNext}><WatchNextGlyph /></IconButton>}
      </div>
      {information}
    </div>
  </section>
  {!isMovie && <div className="episode-layout">
      <div className="panel season-list"><header><h4>Seasons</h4><IconButton className="detail-icon-action" label={refreshing ? 'Refreshing episodes' : 'Refresh episodes'} disabled={refreshing} onClick={() => { setRefreshing(true); window.setTimeout(() => setRefreshing(false), 650); }}><RefreshCw /></IconButton></header>{Array.from({ length: count }, (_, index) => reverseEpisodes ? count - 1 - index : index).map(index => <Button selectOnFocus key={index} primary={season === index + 1} aria-pressed={season === index + 1} onClick={() => setSeason(index + 1)}>Season {index + 1}<span>{index % 2 ? 9 : 8} Episodes</span></Button>)}</div>
      <div ref={episodeListRef} className="panel episode-list"><header><h4>Season {season} · Episodes</h4><div className="season-actions"><IconButton data-tv-color="green" className={`detail-icon-action ${seasonWatched ? 'selected' : ''}`} label={seasonWatched ? 'Mark season unwatched' : 'Mark season watched'} aria-pressed={seasonWatched} onClick={() => toggleWatched(seasonIds)}>{seasonWatched ? <Eye /> : <EyeOff />}</IconButton><IconButton data-tv-color="red" className="detail-icon-action" label={`Download season ${season}`} onClick={() => setModal({ type: 'download', id: item.id, scope: 'season', season })}><DownloadGlyph /></IconButton><IconButton className="detail-icon-action" label="Refresh season" disabled={refreshing} onClick={() => { setRefreshing(true); window.setTimeout(() => setRefreshing(false), 650); }}><RefreshCw /></IconButton><Button aria-pressed={reverseEpisodes} onClick={() => setReverseEpisodes(value => !value)}>{reverseEpisodes ? 'Oldest first' : 'Newest first'}</Button></div></header>
      {(reverseEpisodes ? [...seasonIds].reverse() : seasonIds).map(id => {
        const index = seasonIds.indexOf(id);
        const label = item.id === 'stranger' && season === 3 ? episodes[index] : `Episode ${index + 1}`;
        const saved = state.downloads.some(entry => entry.id === id) || (item.id === 'stranger' && season === 3 && index === 0);
        const progress = episodeProgress(id) ?? 0;
        const current = progress > 0 && progress < 1;
        return <div className={`episode${!isMovie && targetEpisode >= 1 && season === targetSeason && id === `${item.id}-s${targetSeason}e${targetEpisode}` ? ' initial-episode' : ''}`} key={id} data-episode-id={id}>
          <EpisodePlay index={index} label={label} current={current} progress={progress} saved={saved}
            open={() => start(item, `S${season} E${index + 1} · ${label}`)}
            menu={() => setTarget({ id, season, episode: index + 1, label })} />
          <IconButton data-tv-color="green" className={`detail-icon-action ${isWatched(id) ? 'selected' : ''}`} label={isWatched(id) ? `Mark ${label} unwatched` : `Mark ${label} watched`} aria-pressed={isWatched(id)} onClick={() => toggleWatched([id])}>{isWatched(id) ? <Eye /> : <EyeOff />}</IconButton>
          <IconButton data-tv-color="red" className="detail-icon-action" label={saved ? `Open ${label} in Downloads` : `Download ${label}`} onClick={() => saved ? go('downloads') : download(item, id, `S${season} E${index + 1} · Episode`)}><DownloadGlyph /></IconButton>
        </div>;
      })}
      </div>
    </div>}
    {target && <ActionDialog title={target.label}
      subtitle={`S${target.season} E${target.episode} · ${target.label}`} close={closeEpisode}
      actions={[
        { label: 'Play', run: () => { const episode = `S${target.season} E${target.episode} · ${target.label}`; closeEpisode(); start(item, episode); } },
        ...((episodeProgress(target.id) ?? 0) > 0 && !isWatched(target.id) ? [{ label: 'Play from beginning', run: () => {
          updateProfile(current => ({ ...current, progress: { ...current.progress, [target.id]: 0, [item.id]: 0 } }));
          const episode = `S${target.season} E${target.episode} · ${target.label}`;
          closeEpisode();
          start(item, episode);
        } }] : []),
        { label: isWatched(target.id) ? 'Mark unwatched' : 'Mark watched', run: () => { toggleWatched([target.id]); closeEpisode(); } },
        { label: 'Watch from this episode', run: () => {
          const split = seriesEpisodes.findIndex(entry => entry.id === target.id);
          updateProfile(current => {
            const progress = { ...current.progress, [item.id]: 0 };
            seriesEpisodes.forEach((entry, index) => { progress[entry.id] = index < split ? 1 : 0; });
            const tracked = current.watchNext ?? (current.name === 'Personal' ? defaultWatchNext : []);
            return { ...current, progress, watchNext: [...new Set([...tracked, item.id])] };
          });
          closeEpisode();
        } },
      ]} />}
  </>;
}

const libraryArtworkIcon = { 'Live TV': Tv, Movies: Film, 'TV Series': Clapperboard, YouTube: Play };

export function LibraryList({ mode }: { mode: 'Search' | 'Favourites' | 'Watch History' }) {
  const { route, state, profile, visible, favorite, open, start } = useSession();
  const [text, setText] = useState(route[1] ?? '');
  const [type, setType] = useState('All');
  const [showAll, setShowAll] = useState(false);
  const [historyOffset,setHistoryOffset]=useState(0);
  const [{ sort: favSort }, updateFavPrefs] = useBrowsePreferences(`media-hub-mockup-browse:${state.active}:favorites`, 'favorites');
  const search = mode === 'Search';
  const history = mode === 'Watch History';
  const favorites = mode === 'Favourites';
  const kinds = favorites ? ['Live TV', 'Movies', 'TV Series'] : ['Movies', 'TV Series', 'Live TV'];
  const items = (search ? [...media].sort((a, b) => (['dune', 'dune2', 'prophecy', 'dune-channel'].includes(a.id) ? ['dune', 'dune2', 'prophecy', 'dune-channel'].indexOf(a.id) : 9) -
    (['dune', 'dune2', 'prophecy', 'dune-channel'].includes(b.id) ? ['dune', 'dune2', 'prophecy', 'dune-channel'].indexOf(b.id) : 9)) : (history ? profile.history : profile.favorites).map(getMedia))
    .filter(item => visible(item) && (!search || matches(item.title, text)));
  const localItems = history ? items.filter(item => item.kind !== 'YouTube') : items;
  const youtubeHistory = history ? items.filter(item => item.kind === 'YouTube' && profile.progress[item.id] >= 1) : [];
  const unifiedHistoryAll = history && type === 'All';
  const showYouTubeHistory = history && type === 'YouTube';
  const sampleCounts: Record<typeof mode, number[]> = { Favourites: [12, 4, 5, 3], 'Watch History': [24, 8, 12, 4], Search: [6, 3, 1, 2] };
  const seeded = search ? text.toLowerCase() === 'dune' && items.length === 6 : profile.name === 'Personal' && !history && items.length === 6;
  const counts = ['All', ...kinds, ...(history || (!seeded && items.some(item => item.kind === 'YouTube')) ? ['YouTube'] : [])].map<[string, string]>((kind, index) =>
    [kind, `${kind} (${seeded ? sampleCounts[mode][index] : items.filter(item => kind === 'All' || kind === item.kind).length})`]);
  const details = (item: Media, index: number) => history
    ? item.kind === 'YouTube'
      ? `${item.category} · YouTube · Watched`
      : `${({ expanse: 'S2 E4', stranger: 'S3 E2' } as Record<string, string>)[item.id] ?? (item.kind === 'Movies' ? 'Movie' : item.kind)} · ${Math.round((profile.progress[item.id] ?? 0) * 100)}% · Watched ${['2h', '1d', '2d', '3d'][Math.min(index, 3)]} ago`
    : item.kind === 'Live TV' ? (search ? `Live TV · ${item.category}` : 'Live TV') : `${item.kind === 'Movies' ? 'Movie' : item.kind} · ${item.meta}${search && item.seconds && item.kind === 'Movies' ? ` · ${Math.floor(item.seconds / 3600)}h ${Math.floor(item.seconds / 60) % 60}m` : ''}`;
  const sortedFavorites = favorites ? [...items].sort((a, b) => {
    if (favSort === 'updated' || favSort === 'updated_asc') {
      return (media.indexOf(a) - media.indexOf(b)) * (favSort === 'updated_asc' ? -1 : 1);
    }
    return a.title.localeCompare(b.title) * (favSort === 'name_desc' ? -1 : 1);
  }) : items;
  const filtered = unifiedHistoryAll
    ? [...localItems, ...(state.google ? youtubeHistory : [])]
    : (favorites ? sortedFavorites : localItems).filter(item => type === 'All' || item.kind === type);
  const display = history ? filtered.slice(historyOffset,historyOffset+50) : search && seeded && type === 'All' && !showAll ? filtered.slice(0, 4) : filtered;
  return <div className="list-page"><Heading title={mode} browseToolbar={favorites ? 'results' : undefined}>
    {favorites && <div className="browse-actions" role="group" aria-label="Browse actions">
      <BrowseOrderControls kind="favorites" sort={favSort} pinFavorites={false} favoritesOnly hidePin iconOnly
        changeSort={sort => updateFavPrefs({ sort })} changePin={() => {}} />
    </div>}
  </Heading>
    {search && <div className="library-search" data-browse-toolbar="results">
      <Filter label="Search all media..." value={text} change={value => { setText(value); setShowAll(false); }} />
    </div>}
    <div className="library-tabs" data-browse-toolbar="results">
      <Tabs options={counts} value={type} label={`Filter ${mode}`} change={value=>{setType(value);setHistoryOffset(0);}} />
    </div>
    <div data-browse-pane="library">
    {(!history || type !== 'YouTube') && <div className="rows">{display.length ? display.map((item, index) => {
      const ArtworkIcon = libraryArtworkIcon[item.kind];
      return <Row key={item.id} title={item.title} detail={details(item, index)}
      leading={<span className="library-artwork" aria-hidden="true"><ArtworkIcon /></span>} open={() => history ? start(item) : open(item)}
      trailing={item.kind === 'YouTube' ? undefined : history ? <FavoriteIndicator active={profile.favorites.includes(item.id)} />
        : <Favorite title={item.title} active={profile.favorites.includes(item.id)} action={() => favorite(item.id)} />} />;
    }) : <Empty />}</div>}
    {showYouTubeHistory && <section className="youtube-history" aria-label="YouTube watch history">
      {state.google ? <>
        <p className="muted">Videos marked watched in Media Hub.</p>
        {youtubeHistory.length ? <div className="rows">{youtubeHistory.map(item => <Row key={item.id} title={item.title}
          detail={`${item.category} · YouTube · Watched`}
          leading={<span className="library-artwork" aria-hidden="true"><Play /></span>}
          open={() => open(item)}
          /> )}</div>
          : <Empty>No YouTube watch history found</Empty>}
      </> : <Empty>Connect YouTube in Settings for this profile.</Empty>}
    </section>}
    {history&&(historyOffset>0||filtered.length>50)&&<div role="group" aria-label="History page" className="browse-actions">
      <Button disabled={historyOffset===0} onClick={()=>setHistoryOffset(Math.max(0,historyOffset-50))}>Previous page</Button>
      <span role="status">Page {Math.floor(historyOffset/50)+1}</span>
      <Button disabled={historyOffset+50>=filtered.length} onClick={()=>setHistoryOffset(historyOffset+50)}>Next page</Button>
    </div>}
    {!history&&display.length < filtered.length && <div className="show-more search-more"><Button onClick={() => setShowAll(true)}>Show all {filtered.length} results</Button></div>}
    </div>
  </div>;
}
