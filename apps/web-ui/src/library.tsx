import { useState } from 'react';
import { BrowseOrderControls, useBrowsePreferences } from './browse-order';
import type { BaseSort, BrowseSort } from './server-api';
import { useViewState } from './navigation';
import { Check, Grid2X2, Heart, List, MoreHorizontal, Play, Settings } from 'lucide-react';
import { channels, episodes, getMedia, groups, media, movies, recentChannels, series, type Media, type Section } from './catalog';
import { matches, useSession } from './session';
import { Artwork, Button, Card, Dialog, DownloadGlyph, Empty, Favorite, Filter, Heading, IconButton, Row, Shelf, Tabs } from './ui';

export function useCards() {
  const { open, favorite, profile, start } = useSession();
  return (item: Media, options: { favorite?: boolean; caption?: string; progress?: number; play?: boolean } = {}) =>
    options.favorite && item.kind !== 'YouTube' ? <BrowseCard key={item.id} item={item} open={() => open(item)}
      active={profile.favorites.includes(item.id)} watched={(profile.progress[item.id] ?? 0) >= 1} favorite={() => favorite(item.id)} />
      : <Card key={item.id} item={item} open={() => options.play ? start(item) : open(item)}
        active={profile.favorites.includes(item.id)} favorite={options.favorite ? () => favorite(item.id) : undefined}
        caption={options.caption} watched={(profile.progress[item.id] ?? 0) >= 1} progress={options.progress} />;
}

function BrowseCard({ item, open, active, favorite, watched }: { item: Media; open: () => void; active: boolean; favorite: () => void; watched: boolean }) {
  const [menu, setMenu] = useState(false);
  const close = () => setMenu(false);
  return <><Card item={item} open={open} active={active} watched={watched} passiveFavorite onHold={() => setMenu(true)} />
    {menu && <Dialog title={item.title} close={close}><footer>
      <Button primary onClick={() => { favorite(); close(); }}>{active ? 'Remove from favourites' : 'Add to favourites'}</Button>
    </footer></Dialog>}</>;
}

export function Home() {
  const { profile, state, visible } = useSession();
  const card = useCards();
  const recent = (profile.recentChannels ?? (profile.name === 'Personal' ? recentChannels : [])).map(getMedia).filter(item => item.kind === 'Live TV' && item.category !== 'Adult' && visible(item));
  const resume = [...new Set(['breaking', 'light', 'dune', 'stranger', 'hidden', ...profile.history])];
  const next = [['westworld', 'S2 E4'], ['calculus', ''], ['succession', 'S3 E5'], ['mandalorian', 'S2 E7'], ['slow', ''], ['expanse', 'S2 E5'], ['thrones', 'S1 E1']];
  const continuing = resume.map(getMedia).filter(item => visible(item) && profile.progress[item.id] > 0 && profile.progress[item.id] < 1 && (item.kind !== 'YouTube' || (state.google && state.includeContinue)));
  return <div className="home"><Heading title="Home" />
    <Shelf title="Recently Opened Channels">{recent.length ? recent.map(item => card(item)) : <Empty>No channels opened yet</Empty>}</Shelf>
    <Shelf title="Continue Watching">{continuing.length ? continuing.map(item => card(item, {
      play: true, progress: profile.progress[item.id],
      caption: `${({ breaking: 'S4 E6', stranger: 'S3 E2', dune: '2021' } as Record<string, string>)[item.id] ?? (item.kind === 'YouTube' ? item.category : item.meta)} · ${Math.round(profile.progress[item.id] * 100)}%${item.kind === 'YouTube' ? ' watched' : ''}`,
    })) : <Empty>No titles in progress</Empty>}</Shelf>
    <Shelf title="Watch Next">{next.map(([id, episode]) => ({ item: getMedia(id), episode })).filter(({ item }) => visible(item) && (item.kind !== 'YouTube' || (state.google && state.includeNext))).map(({ item, episode }) => card(item, { caption: episode ? `Next: ${episode}` : `${item.category} · New upload` }))}</Shelf>
  </div>;
}

export function Categories({ section, value, change }: { section: Section; value: string; change: (value: string) => void }) {
  const { profile, setModal } = useSession();
  const group = groups[section];
  const count = { 'Live TV': 24, Movies: 58, 'TV Series': 42 }[section];
  const rows: [string, string][] = [[group.all, group.total], ['Favourites', group.favorites], ...[...group.values, ...group.extra].filter(([key]) => !profile.excluded[section].includes(key))];
  return <aside className="panel categories">
    <header><h3>Categories ({count})</h3><IconButton label={`Manage ${section} categories`} onClick={() => setModal({ type: 'categories', section })}><Settings /></IconButton></header>
    {rows.map(([label, total]) => <Button selectOnFocus key={label} primary={value === label} aria-pressed={value === label} onClick={() => change(label)}>{label === 'Favourites' && <Heart size={14} />}{label}<small>{total}</small></Button>)}
  </aside>;
}

export function useBrowse(section: Section) {
  const [category, setCategory] = useViewState('category', groups[section].all);
  const [query, setQuery] = useViewState('filter', '');
  const [list, setList] = useViewState('list', false);
  const [sort, setSort] = useViewState<BrowseSort>('browse-sort', section === 'Movies' ? 'name' : 'recent');
  const [fallback, setFallback] = useViewState<BaseSort>('browse-fallback', 'name');
  const order = sort === 'recent' ? fallback : sort;
  const [pinFavorites, setPinFavorites] = useViewState('browse-pin', true);
  const { profile, visible } = useSession();
  const selected = profile.excluded[section].includes(category) ? groups[section].all : category;
  const includes = (item: Media) => visible(item) && matches(item.title, query) &&
    (selected === groups[section].all || (selected === 'Favourites' ? profile.favorites.includes(item.id) : selected === item.category));
  const source = section === 'Live TV' ? channels : section === 'Movies' ? movies : series;
  const played = section === 'Live TV' ? profile.recentChannels ?? (profile.name === 'Personal' ? recentChannels : []) : profile.history;
  const rank = (id: string) => played.includes(id) ? played.indexOf(id) : played.length;
  const items = source.filter(includes).sort((a,b) => {
    if (pinFavorites) {
      const pinned = Number(profile.favorites.includes(b.id)) - Number(profile.favorites.includes(a.id));
      if (pinned) return pinned;
    }
    if (sort === 'recent' && rank(a.id) !== rank(b.id)) return rank(a.id) - rank(b.id);
    if (order === 'channel_number' || order === 'channel_number_desc')
      return (source.indexOf(a) - source.indexOf(b)) * (order === 'channel_number' ? 1 : -1);
    // The fixture has no update timestamps; its supplied order stands in for newest-first.
    if (order === 'updated') return source.indexOf(a) - source.indexOf(b);
    return a.title.localeCompare(b.title) * (order === 'name_desc' ? -1 : 1);
  });
  const tools = <><Filter label={`Filter ${section === 'Live TV' ? 'channels' : section.toLowerCase()}...`} value={query} change={setQuery} />
    <div className="browse-actions" role="group" aria-label="Browse actions"><IconButton label="List view" aria-pressed={list} onClick={() => setList(true)}><List /></IconButton>
    <IconButton label="Grid view" aria-pressed={!list} onClick={() => setList(false)}><Grid2X2 /></IconButton>
    <BrowseOrderControls kind={section === 'Live TV' ? 'live' : section === 'Movies' ? 'movie' : 'series'}
      sort={sort} pinFavorites={pinFavorites} favoritesOnly={selected === 'Favourites'}
      changeSort={value => { if (value !== 'recent') setFallback(value); setSort(value); }} changePin={setPinFavorites} /></div></>;
  return { category: selected, setCategory, includes, items, list, tools };
}

export function Browse({ section }: { section: 'Movies' | 'TV Series' }) {
  const { list, tools, category, setCategory, items } = useBrowse(section);
  const { open, profile, favorite } = useSession();
  const card = useCards();
  return <><Heading title={section}>{tools}</Heading><div className="browse-layout">
    <Categories section={section} value={category} change={setCategory} />
    <section>
      {items.length ? list ? items.map(item => <Row key={item.id} title={item.title} detail={item.meta} open={() => open(item)} trailing={<Favorite title={item.title} active={profile.favorites.includes(item.id)} action={() => favorite(item.id)} />} />)
        : <div className="poster-grid">{items.map(item => card(item, { favorite: true }))}</div> : <Empty />}
    </section>
  </div></>;
}

export function Details({ item }: { item: Media }) {
  const { go, back, start, favorite, profile, state, download, setModal } = useSession();
  const isMovie = item.kind === 'Movies';
  const [tab, setTab] = useViewState('details-tab', 'Seasons');
  const [season, setSeason] = useViewState('season', item.id === 'stranger' ? 3 : 1);
  const [more, setMore] = useState(false);
  const count = Number.parseInt(item.meta) || 1;
  const episodeCount = season % 2 ? 8 : 9;
  const active = profile.favorites.includes(item.id);
  const catalogPath = isMovie ? 'movies' : 'series';
  const synopsis = item.id === 'oppenheimer' ? 'The story of J. Robert Oppenheimer and the development of the atomic bomb during World War II.' : item.id === 'stranger'
    ? 'When a young boy vanishes, a small town uncovers a mystery involving secret experiments, supernatural forces and a strange girl.' : `Explore ${item.title} from the ${item.category} collection.`;
  return <><Heading title={item.title} back={() => { if (!back()) go(catalogPath); }} /><section className={`detail-hero ${isMovie ? 'movie-hero' : ''}`}>
    <Artwork item={item} /><div><h2>{item.title}</h2><p className="muted">{item.id === 'oppenheimer' ? '2023 · 3h 0m · Drama, History' : item.id === 'stranger' ? '2016 · 4 Seasons · Sci-Fi, Drama' : `${item.meta} · ${item.category}`}</p>
      <div className="actions">
        <Button primary data-focus-id="details-play" onClick={() => start(item, !isMovie && item.id === 'stranger' ? 'S3 E2 · The Mall Rats' : undefined)}><Play fill="currentColor" />{item.id === 'stranger' ? 'Resume S3 E2' : profile.progress[item.id] > 0 && profile.progress[item.id] < 1 ? 'Resume' : 'Play'}</Button>
        <Button tabIndex={-1} onClick={() => favorite(item.id)} aria-pressed={active}><Heart fill={active ? 'currentColor' : 'none'} />{active ? 'Favourited' : 'Favourite'}</Button>
        <Button onClick={() => download(item)}><DownloadGlyph />Download {isMovie ? 'movie' : 'series'}</Button>
        <Button aria-label="More title actions" aria-expanded={more} onClick={() => setMore(!more)}><MoreHorizontal /></Button>
        {more && <Button onClick={() => go('downloads')}>Open downloads</Button>}
      </div>
      <p className="synopsis">{synopsis}</p>
      {isMovie && item.id === 'oppenheimer' && <dl className="credits"><dt>Director</dt><dd>Christopher Nolan</dd><dt>Cast</dt><dd>Cillian Murphy, Emily Blunt, Matt Damon</dd><dt>Audio</dt><dd>English, AC3 5.1</dd><dt>Subtitles</dt><dd>English, Spanish, French</dd></dl>}
    </div>
  </section>
  {!isMovie && <><Tabs value={tab} change={setTab} options={['Seasons', 'Episodes', 'Details']} />
    {tab === 'Details' ? <p className="panel details-extra">{synopsis}</p> : <div className={`episode-layout ${tab === 'Episodes' ? 'episodes-only' : ''}`}>
      {tab === 'Seasons' && <div className="panel season-list"><h4>Seasons</h4>{Array.from({ length: count }, (_, index) => <Button selectOnFocus key={index} aria-pressed={season === index + 1} primary={season === index + 1} onClick={() => setSeason(index + 1)}>Season {index + 1}<span>{index % 2 ? 9 : 8} Episodes</span></Button>)}</div>}
      <div className="panel episode-list"><header><h4>Season {season} · Episodes</h4><Button onClick={() => setModal({ type: 'download', id: item.id, season })}><DownloadGlyph /> Download season</Button></header>
      {Array.from({ length: item.id === 'stranger' && season === 3 ? episodes.length : episodeCount }, (_, index) => {
        const label = item.id === 'stranger' && season === 3 ? episodes[index] : `Episode ${index + 1}`;
        const id = `${item.id}-s${season}e${index + 1}`;
        const saved = state.downloads.some(entry => entry.id === id) || (item.id === 'stranger' && season === 3 && index === 0);
        const current = item.id === 'stranger' && season === 3 && index === 1;
        return <div className={`episode ${current ? 'selected' : ''}`} key={id}>
          <button onClick={() => start(item, `S${season} E${index + 1} · ${label}`)}>{index + 1}. {label} <span>· {index === 2 ? '49' : index === 3 ? '52' : '50'}m</span>{current && <Play size={13} fill="currentColor" />}{saved && <Check size={13} />}</button>
          <Button onClick={() => saved ? go('downloads') : download(item, id, `S${season} E${index + 1} · Episode`)}><DownloadGlyph />{saved ? 'Saved' : 'Download'}</Button>
        </div>;
      })}
      </div>
    </div>}
  </>}
  </>;
}

export function LibraryList({ mode }: { mode: 'Search' | 'Favourites' | 'Watch History' }) {
  const { route, profile, updateProfile, visible, favorite, open, start } = useSession();
  const [text, setText] = useViewState('search-text', route[1] ?? '');
  const [type, setType] = useViewState('result-kind', 'All');
  const [menu, setMenu] = useState('');
  const [showAll, setShowAll] = useViewState('show-all', false);
  const [{ sort: favSort }, updateFavPrefs] = useBrowsePreferences(`media-hub-fixture-browse:${profile.name}:favorites`, 'favorites');
  const search = mode === 'Search';
  const history = mode === 'Watch History';
  const favorites = mode === 'Favourites';
  const kinds = favorites ? ['Live TV', 'Movies', 'TV Series'] : ['Movies', 'TV Series', 'Live TV'];
  const items = (search ? [...media].sort((a, b) => (['dune', 'dune2', 'prophecy', 'dune-channel'].includes(a.id) ? ['dune', 'dune2', 'prophecy', 'dune-channel'].indexOf(a.id) : 9) -
    (['dune', 'dune2', 'prophecy', 'dune-channel'].includes(b.id) ? ['dune', 'dune2', 'prophecy', 'dune-channel'].indexOf(b.id) : 9)) : (history ? profile.history : profile.favorites).map(getMedia))
    .filter(item => visible(item) && (!search || matches(item.title, text)));
  const sampleCounts: Record<typeof mode, number[]> = { Favourites: [12, 4, 5, 3], 'Watch History': [24, 8, 12, 4], Search: [6, 3, 1, 2] };
  const seeded = search ? text.toLowerCase() === 'dune' && items.length === 6 : profile.name === 'Personal' && items.length === (history ? 5 : 6);
  const counts = ['All', ...kinds, ...(!seeded && items.some(item => item.kind === 'YouTube') ? ['YouTube'] : [])].map<[string, string]>((kind, index) =>
    [kind, `${kind} (${seeded ? sampleCounts[mode][index] : items.filter(item => kind === 'All' || kind === item.kind).length})`]);
  const details = (item: Media, index: number) => history
    ? `${({ expanse: 'S2 E4', stranger: 'S3 E2' } as Record<string, string>)[item.id] ?? (item.kind === 'Movies' ? 'Movie' : item.kind)} · ${Math.round((profile.progress[item.id] ?? 0) * 100)}% · Watched ${['2h', '1d', '2d', '3d'][Math.min(index, 3)]} ago`
    : item.kind === 'Live TV' ? (search ? `Live TV · ${item.category}` : 'Live TV') : `${item.kind === 'Movies' ? 'Movie' : item.kind} · ${item.meta}${search && item.seconds && item.kind === 'Movies' ? ` · ${Math.floor(item.seconds / 3600)}h ${Math.floor(item.seconds / 60) % 60}m` : ''}`;
  const sortedItems = favorites ? [...items].sort((a, b) => {
    if (favSort === 'updated' || favSort === 'updated_asc') {
      return (media.indexOf(a) - media.indexOf(b)) * (favSort === 'updated_asc' ? -1 : 1);
    }
    return a.title.localeCompare(b.title) * (favSort === 'name_desc' ? -1 : 1);
  }) : items;
  const filtered = sortedItems.filter(item => type === 'All' || item.kind === type);
  const display = search && seeded && type === 'All' && !showAll ? filtered.slice(0, 4) : filtered;
  return <div className="list-page"><Heading title={mode} browseToolbar={favorites ? 'results' : undefined}>
    {favorites && <div className="browse-actions" role="group" aria-label="Browse actions">
      <BrowseOrderControls kind="favorites" sort={favSort} pinFavorites={false} favoritesOnly hidePin
        changeSort={sort => updateFavPrefs({ sort })} changePin={() => {}} />
    </div>}
  </Heading>
    {search && <Filter label="Search all media..." value={text} change={value => { setText(value); setShowAll(false); }} />}
    <Tabs options={counts} value={type} change={setType} />
    <div className="rows">{display.length ? display.map((item, index) => <Row key={item.id} title={item.title} detail={details(item, index)} open={() => history ? start(item) : open(item)}
      trailing={history ? <div className="row-actions">{menu === item.id && <Button onClick={() => { updateProfile(current => ({ ...current, history: current.history.filter(id => id !== item.id) })); setMenu(''); }}>Remove from history</Button>}<IconButton label={`Actions for ${item.title}`} onClick={() => setMenu(menu === item.id ? '' : item.id)}><MoreHorizontal /></IconButton></div>
        : <Favorite title={item.title} active={profile.favorites.includes(item.id)} action={() => favorite(item.id)} />} />) : <Empty />}</div>
    {display.length < filtered.length && <div className="show-more search-more"><Button onClick={() => setShowAll(true)}>Show all {filtered.length} results</Button></div>}
  </div>;
}
