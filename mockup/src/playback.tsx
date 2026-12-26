import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { ChevronLeft, ChevronRight, History, Maximize, Minimize, Pause, Play, RefreshCw, RotateCcw, RotateCw, Search, Settings, SkipBack, SkipForward, Volume2, VolumeX } from 'lucide-react';
import { adjacentEpisode, channels, clock, getMedia, recentChannels, recorded, times, type Media } from './catalog';
import { Categories, orderBrowseItems, useBrowse } from './library';
import { BrowseOrderControls, useBrowsePreferences } from './browse-order';
import { isDirectionalSelection } from './navigation';
import { matches, useSession } from './session';
import { ActionDialog, Artwork, Button, CatchupDates, DownloadGlyph, RecordGlyph, Empty, Favorite, Filter, Heading, HoldButton, IconButton, MaterialIcon, Meter, Row } from './ui';

function isTvLayout() {
  return new URLSearchParams(window.location.search).get('layout') === 'tv';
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

interface OverlayProps {
  title: string;
  episode?: string;
  subtitle?: ReactNode;
  headerRight?: ReactNode;
  footerTitle?: string;
  surfaceColor: string;
  playing: boolean;
  playLabel?: string;
  onTogglePlay: () => void;
  muted: boolean;
  onToggleMute: () => void;
  onBack: () => void;
  seekable?: boolean;
  position?: number;
  duration?: number;
  onSeekTo?: (value: number) => void;
  onSeekBy?: (delta: number) => void;
  captions: boolean;
  onToggleCaptions: () => void;
  speed?: number;
  onChangeSpeed?: (value: number) => void;
  onFullscreen?: () => void;
  isFullscreen?: boolean;
  isTv: boolean;
  autoFocusPlay?: boolean;
  live?: boolean;
  onCycle?: (direction: -1 | 1) => void;
}

function PlaybackOverlay({
  title, episode, subtitle, headerRight, footerTitle, surfaceColor,
  playing, playLabel, onTogglePlay, muted, onToggleMute, onBack,
  seekable, position = 0, duration = 0, onSeekTo, onSeekBy,
  captions, onToggleCaptions, speed, onChangeSpeed,
  onFullscreen, isFullscreen, isTv, autoFocusPlay, onCycle, live,
}: OverlayProps) {
  const [options, setOptions] = useState(false);
  const [audioTrack, setAudioTrack] = useState('auto');
  const [controlsVisible, setControlsVisible] = useState(true);
  const playButton = useRef<HTMLButtonElement>(null);
  const settingsButton = useRef<HTMLButtonElement>(null);
  const chrome = useRef<HTMLDivElement>(null);
  const hideTimer = useRef<number | undefined>(undefined);

  function scheduleHide() {
    window.clearTimeout(hideTimer.current);
    if (!playing || options) return;
    hideTimer.current = window.setTimeout(() => setControlsVisible(false), 3000);
  }

  function wakeControls() {
    setControlsVisible(true);
    scheduleHide();
  }

  useEffect(() => {
    if (!playing || options) {
      window.clearTimeout(hideTimer.current);
      setControlsVisible(true);
      return;
    }
    scheduleHide();
    return () => window.clearTimeout(hideTimer.current);
  }, [playing, options]);

  useEffect(() => {
    if (autoFocusPlay) playButton.current?.focus({ preventScroll: true });
  }, [autoFocusPlay]);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key !== 'Escape' || event.defaultPrevented || document.fullscreenElement) return;
      event.preventDefault();
      if (options) {
        setOptions(false);
        settingsButton.current?.focus({ preventScroll: true });
      } else {
        onBack();
      }
    }
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [options, onBack]);

  useEffect(() => {
    if (!live || options || !onCycle) return;
    function switchChannel(event: KeyboardEvent) {
      if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ||
          document.querySelector('dialog[open]')) return;
      const active = document.activeElement;
      if (active !== document.body && !chrome.current?.parentElement?.contains(active)) return;
      event.preventDefault();
      wakeControls();
      if (!event.repeat) onCycle?.(event.key === 'ArrowUp' ? -1 : 1);
    }
    window.addEventListener('keydown', switchChannel, true);
    return () => window.removeEventListener('keydown', switchChannel, true);
  });

  const progress = duration > 0 ? (position / duration) * 100 : 0;

  return <>
    <div className="video-surface" style={{ backgroundColor: surfaceColor }}>
      {captions && <span className="caption">[Simulated playback]</span>}
    </div>
    <div ref={chrome} className={`overlay-chrome ${controlsVisible ? '' : 'is-hidden'}`}
      onPointerMove={wakeControls} onPointerDown={wakeControls} onKeyDown={wakeControls} onFocus={wakeControls}>
    <header className="overlay-header">
      <div>
        <h1><IconButton label="Back" onClick={onBack}><ChevronLeft /></IconButton>{title}{episode && <span>{episode}</span>}</h1>
        {subtitle && <div className="overlay-subtitle">{subtitle}</div>}
      </div>
      {headerRight}
    </header>
    <footer className="overlay-footer">
      {footerTitle && <h2>{footerTitle}</h2>}
      {seekable && <input className="seek" type="range" aria-label="Playback position" min="0" max={duration} value={position}
        onChange={event => onSeekTo?.(Number(event.target.value))}
        style={{ background: `linear-gradient(to right, var(--accent) ${progress}%, var(--line) 0)` }} />}
      {options && <div className="player-options" role="group" aria-label="Playback options">
        <label>Audio
          <select aria-label="Audio track" value={audioTrack} onChange={event => setAudioTrack(event.target.value)}>
            <option value="auto">Auto (Original)</option>
            <option value="stereo">English Stereo</option>
          </select>
        </label>
        <label>Subtitles
          <select aria-label="Subtitle track" value={captions ? 'en' : 'off'} onChange={event => { if ((event.target.value === 'en') !== captions) onToggleCaptions(); }}>
            <option value="off">Off</option>
            <option value="en">English (Simulated)</option>
          </select>
        </label>
        {speed !== undefined && onChangeSpeed && <label>Speed
          <select aria-label="Playback speed" value={speed} onChange={event => onChangeSpeed(Number(event.target.value))}>
            <option value={.5}>0.5×</option><option value={1}>1×</option><option value={1.5}>1.5×</option><option value={2}>2×</option>
          </select>
        </label>}
      </div>}
      <div className="playback-controls">
        {onCycle && <IconButton label={live ? "Previous channel" : "Previous episode"} onClick={() => onCycle(-1)}><SkipBack /></IconButton>}
        <IconButton ref={playButton} label={playLabel ?? (playing ? 'Pause' : 'Play')} onClick={onTogglePlay}>{playing ? <Pause /> : <Play />}</IconButton>
        {onCycle && <IconButton label={live ? "Next channel" : "Next episode"} onClick={() => onCycle(1)}><SkipForward /></IconButton>}
        {seekable && <>
          <Button aria-label="Back 10 seconds" onClick={() => onSeekBy?.(-10)}><RotateCcw />10</Button>
          <Button aria-label="Forward 10 seconds" onClick={() => onSeekBy?.(10)}><RotateCw />10</Button>
        </>}
        <span className="playback-time">{seekable ? `${clock(position)} / ${clock(duration)}` : ''}</span>
        <IconButton label={muted ? 'Unmute' : 'Mute'} onClick={onToggleMute}>{muted ? <VolumeX /> : <Volume2 />}</IconButton>
        <IconButton ref={settingsButton} label="Playback settings" aria-expanded={options} onClick={() => setOptions(!options)}><Settings /></IconButton>
        {!isTv && onFullscreen && <IconButton label={isFullscreen ? 'Exit fullscreen' : 'Fullscreen'} onClick={onFullscreen}>{isFullscreen ? <Minimize /> : <Maximize />}</IconButton>}
      </div>
    </footer>
    </div>
  </>;
}

const mockLiveSelections = new Map<string, string>();

export function Live({ focusChannels = false }: { focusChannels?: boolean }) {
  const { route, go, open, profile, favorite, download, state } = useSession();
  const { tools, category, setCategory, items: available, list, more } = useBrowse('Live TV');
  const selected = getMedia(route[1] ?? 'sky');
  const routedPlayback = route[2] === 'play';
  const memoryKey = (name: string) => JSON.stringify([state.active, name]);
  const channel = available.find(item => item.id === route[1]) ?? available.find(item => item.id === mockLiveSelections.get(memoryKey(category))) ?? available[0] ?? selected;
  function cycleChannel(direction: -1 | 1) {
    const index = available.findIndex(item => item.id === channel.id);
    const next = available[(index + direction + available.length) % available.length];
    if (!next || next.id === channel.id) return;
    mockLiveSelections.set(memoryKey(category), next.id);
    go(`live/${next.id}${routedPlayback ? '/play' : ''}`, true);
  }
  function changeCategory(next: string) {
    if (next === category) return;
    if (available.length) mockLiveSelections.set(memoryKey(category), channel.id);
    setCategory(next);
    go(`live/${mockLiveSelections.get(memoryKey(next)) ?? ''}`.replace(/\/$/, ''), true);
  }
  const [playing, setPlaying] = useState(true);
  const [muted, setMuted] = useState(false);
  const [captions, setCaptions] = useState(false);
  const [expanded, setFull] = useState(false);
  const full = routedPlayback || expanded;
  const [actionChannel, setActionChannel] = useState<Media | null>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const restoring = useRef(false);
  const channelList = useRef<HTMLElement>(null);
  const overlayRef = useRef<HTMLDivElement>(null);
  const isTv = isTvLayout();
  const browserFullscreen = useFullscreenState();
  function close() {
    if (document.fullscreenElement) void document.exitFullscreen()?.catch(() => {});
    if (routedPlayback) { history.back(); return; }
    restoring.current = true;
    setFull(false);
  }
  useLayoutEffect(() => {
    if (full || !restoring.current) return;
    restoring.current = false;
    opener.current?.focus({ preventScroll: true });
  }, [full]);
  useEffect(() => {
    if (!focusChannels) return;
    const target = channelList.current?.querySelector<HTMLElement>('.channel-row.selected > button:not(.favorite)')
      ?? channelList.current?.querySelector<HTMLElement>('.channel-row > button:not(.favorite)');
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: 'nearest' });
  }, [focusChannels]);
  return <div className="live-page"><Heading title="Live TV" browseToolbar>{tools}</Heading>
    <div className="live-layout">
      <Categories section="Live TV" value={category} change={changeCategory} />
      <section ref={channelList} data-browse-pane="channels" className={`panel channel-list ${list ? 'compact-channels' : ''}`}><h3>{category} {category === 'All Channels' && '(684)'}</h3>
        {available.length ? available.map(item => <div key={item.id} className={`channel-row ${channel.id === item.id ? 'selected' : ''}`}>
          <HoldButton data-navigation="preview-on-focus" aria-current={channel.id === item.id || undefined}
            onFocus={() => {
              if (!isDirectionalSelection() || item.id === channel.id || full || actionChannel) return;
              mockLiveSelections.set(memoryKey(category), item.id);
              go(`live/${item.id}`, true);
            }}
            onHold={() => setActionChannel(item)}
            onClick={() => { mockLiveSelections.set(memoryKey(category), item.id); open(item); }}>
            <small>{String(channels.indexOf(item) + 1).padStart(3, '0')}</small><b>{item.logo || <MaterialIcon name="crop_16_9" />}</b><span>{item.title}{item.catchup && <small className="accent"><MaterialIcon name="history" className="inline-icon" />Catch-up</small>}</span>
          </HoldButton><Favorite title={item.title} active={profile.favorites.includes(item.id)} action={() => favorite(item.id)} />
        </div>) : <Empty />}
        {more}
      </section>
      <section className="live-preview" data-browse-pane="preview">
        {!available.length ? <Empty>No channels available.</Empty> : <>{full ? <div ref={overlayRef} className="live-video fixture-fullscreen player-overlay">
          <PlaybackOverlay
            live
            onCycle={cycleChannel}
            title={channel.title}
            subtitle={<p className="muted">{channel.id === 'sky' ? 'Premier League: Man City vs Liverpool' : 'Now playing · Live programming'}</p>}
            headerRight={<span className="live-badge">LIVE</span>}
            surfaceColor="var(--live)"
            playing={playing}
            playLabel={playing ? 'Pause live TV' : 'Play live TV'}
            onTogglePlay={() => setPlaying(!playing)}
            muted={muted}
            onToggleMute={() => setMuted(!muted)}
            onBack={close}
            captions={captions}
            onToggleCaptions={() => setCaptions(!captions)}
            isFullscreen={browserFullscreen}
            onFullscreen={() => toggleBrowserFullscreen(overlayRef.current)}
            isTv={isTv}
            autoFocusPlay
          />
        </div> : <div className="live-video"><span className="live-badge">LIVE</span></div>}
        <div className="live-title"><h2>{channel.title}</h2><div className="live-channel-actions">
          <IconButton className="detail-icon-action" label="Play channel" onClick={event => { opener.current = event.currentTarget; setPlaying(true); setFull(true); }}><Play fill="currentColor" /></IconButton>
          {channel.catchup && <IconButton className="detail-icon-action" label="Open catch-up" onClick={() => go(`catchup/${channel.id}`)}><History /></IconButton>}
          <IconButton className="detail-icon-action" label="Start recording" onClick={() => { download(channel, `recording-${channel.id}`, 'Live TV recording'); go('downloads'); }}><RecordGlyph /></IconButton>
        </div></div>
        <p className="muted">{channel.id === 'sky' ? 'Premier League: Man City vs Liverpool' : 'Now playing · Live programming'}</p>
        <div className="epg-progress"><span>14:00 – 16:00</span><Meter value={.68} /><span className="accent">Live</span></div>
        <h3>Upcoming programs</h3>
        {['Premier League Highlights', 'Football Today', 'EFL: Leicester vs Leeds', 'The Locker Room'].map((name, i) => <div className="epg-row" key={name}><span>{['16:00 – 17:00', '17:00 – 18:00', '18:00 – 20:00', '20:00 – 21:00'][i]}</span>{channel.id === 'sky' ? name : ['Afternoon update', 'Today on TV', 'Evening program', 'Late edition'][i]}</div>)}
        </>}
      </section>
    </div>
    {actionChannel && <ActionDialog title={actionChannel.title} subtitle="Live TV · Channel" close={() => setActionChannel(null)} actions={[
      { label: profile.favorites.includes(actionChannel.id) ? 'Remove from favourites' : 'Add to favourites', primary: true, run: () => { favorite(actionChannel.id); setActionChannel(null); } },
    ]} />}
  </div>;
}

const dates = ['Wed 2', 'Thu 3', 'Fri 4', 'Sat 5', 'Sun 6', 'Mon 7', 'Today'];
export function catchupReturnPath(route: string[]) {
  return `catchup/${route[1]}/${route[3] ?? dates.length - 1}/${route[4] ?? ''}`;
}

export function Catchup() {
  const { route, go, visible, profile, state, favorite, download } = useSession();
  const [prefs, updatePrefs] = useBrowsePreferences(`media-hub-mockup-browse:${state.active}:catchup`, 'live', 'channel_number');
  const [query, setQuery] = useState(() => new URLSearchParams(route[3]).get('q') ?? '');
  const [searchOpen, setSearchOpen] = useState(!!query);
  const [selectedId, setSelectedId] = useState(route[1] ?? '');
  const [day, setDay] = useState(Number(route[2] ?? dates.length - 1));
  const [scanRunning, setScanRunning] = useState(false);
  const guide = useRef<HTMLElement>(null);
  const channelList = useRef<HTMLElement>(null);
  const searchButton = useRef<HTMLButtonElement>(null);
  const available = orderBrowseItems(channels, item => !!item.catchup && visible(item) && matches(item.title, query),
    profile.favorites, profile.recentChannels ?? (profile.name === 'Personal' ? recentChannels : []), prefs);
  const channel = available.find(item => item.id === selectedId) ?? available[0];
  useLayoutEffect(() => {
    if (channel && channel.id !== selectedId) {
      setSelectedId(channel.id);
      setDay(dates.length - 1);
    }
    guide.current?.scrollTo({ top: 0, behavior: 'instant' });
    setScanRunning(false);
  }, [channel?.id]);
  useEffect(() => {
    if (!scanRunning) return;
    const timer = window.setTimeout(() => setScanRunning(false), 1200);
    return () => window.clearTimeout(timer);
  }, [scanRunning]);
  const closeSearch = () => {
    setQuery('');
    setSearchOpen(false);
    requestAnimationFrame(() => searchButton.current?.focus());
  };
  const back = () => {
    if (searchOpen) closeSearch();
    else go(channel ? `live/${channel.id}` : 'live');
  };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.key !== 'Escape' || document.querySelector('dialog[open]')) return;
      event.preventDefault();
      back();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [searchOpen, channel?.id, go]);
  useEffect(() => {
    if (document.activeElement?.closest('.sidebar nav')) return;
    const target = channelList.current?.querySelector<HTMLElement>('.selected .row-main')
      ?? channelList.current?.querySelector<HTMLElement>('.row-main');
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: 'nearest' });
  }, []);
  return <><Heading title="Live TV / Catch-up" browseToolbar="heading" back={back}>
    <div className="browse-actions" role="group" aria-label="Browse actions">
      <IconButton label="Refresh selected catch-up guide" data-catchup-refresh="" aria-busy={scanRunning} aria-disabled={scanRunning || !channel}
        onClick={() => { if (channel && !scanRunning) setScanRunning(true); }}><RefreshCw className={scanRunning ? 'catchup-refresh-spinning' : ''} /></IconButton>
      <BrowseOrderControls kind="live" sort={prefs.sort} pinFavorites={prefs.pinFavorites} favoritesOnly={false} iconOnly
        changeSort={sort => updatePrefs({sort})} changePin={pinFavorites => updatePrefs({pinFavorites})} />
      <IconButton ref={searchButton} label={searchOpen ? 'Hide search' : 'Filter channels'} aria-expanded={searchOpen}
        onClick={() => searchOpen ? closeSearch() : setSearchOpen(true)}><Search /></IconButton>
    </div>
    {searchOpen && <Filter label="Filter channels" value={query} autoFocus onClose={closeSearch} change={setQuery} />}
  </Heading>
    <div className="catch-layout"><aside ref={channelList} className="panel catch-channels" data-browse-pane="categories">
      <h3>Catch-up channels</h3><small>Channels with advertised or verified recordings</small>
      {scanRunning && <small role="status">Refreshing selected channel and date…</small>}
      <div className="catchup-channel-rows">{available.length ? available.map(item => <div className={item.id === channel?.id ? 'selected' : ''} key={item.id}>
        <Row selectOnFocus selected={item.id === channel?.id} title={item.title} detail="Catch-up available" open={() => {
          if (channel?.id !== item.id) { setSelectedId(item.id); setDay(dates.length - 1); }
        }} trailing={<Favorite title={item.title} active={profile.favorites.includes(item.id)} action={() => favorite(item.id)} />} />
      </div>) : <Empty>{query.trim() ? <>No matching catch-up channels <Button onClick={closeSearch}>Clear search</Button></> : 'No catch-up channels available'}</Empty>}</div>
    </aside><section ref={guide} className="panel guide" data-browse-pane="results">{channel ? <><h2>{channel.title}</h2><p className="accent"><MaterialIcon name="history" className="inline-icon" />Catch-up available · Up to 7 days (example)</p>
      <CatchupDates days={dates.map(date => ({ key: date, short: date }))} currentDay={day} onSelect={setDay} toolbarAttr="results" />
      <h3>{['Wednesday, Dec 2', 'Thursday, Dec 3', 'Friday, Dec 4', 'Saturday, Dec 5', 'Sunday, Dec 6', 'Monday, Dec 7', 'Today'][day]} · Recorded programs</h3>
      {recorded.map((title, index) => <div className="catchup-program" key={title}>
        <button className={`program ${index === 3 && day === 5 ? 'selected' : ''}`} aria-label={`Watch ${title}`} title={`Watch ${title}`}
          onClick={() => go(`catch-player/${channel.id}/${index}/${day}/${new URLSearchParams(query ? {q:query} : {}).toString()}`)}>
          <span>{times[index]}</span><strong>{title}</strong><span className="accent"><Play fill="currentColor" aria-hidden="true" /></span>
        </button>
        <IconButton className="detail-icon-action" label={`Download ${title}`} onClick={() =>
          download({ ...channel, title }, `catch-${channel.id}-${index}-${day}`, `Catch-up · ${title} · ${dates[day]} · ${times[index]}`)}>
          <DownloadGlyph />
        </IconButton>
      </div>)}
      <small>Recording availability and retention are provided by your portal.</small>
    </> : <Empty>Select a catch-up channel.</Empty>}</section></div></>;
}

export function Player({ mode, onEnded }: { onEnded: () => void; mode: 'video' | 'catch-player' | 'youtube-player' }) {
  const { route, go, state, setState, profile, updateProfile, favorite } = useSession();
  const item = getMedia(route[1] ?? 'stranger');
  const catchup = mode === 'catch-player';
  const youtube = mode === 'youtube-player';
  const showQueue = youtube && state.paired;
  const index = Number(route[2] ?? 3);
  const title = catchup ? recorded[index] ?? recorded[3] : item.title;
  const duration = catchup ? ([1, 2, 1, 2, 1, 2, 1, 2][index] ?? 2) * 3600 : item.seconds ?? 3000;
  const episode = !catchup && !youtube ? route[2] : undefined;
  const key = catchup ? `catch-${item.id}-${index}-${route[3] ?? 5}` : item.id;
  const [position, setPosition] = useState(() => {
    const progress = profile.progress[key] ?? (catchup && index === 3 ? .38 : 0);
    return progress >= 1 ? 0 : Math.round(progress * duration);
  });
  const [playing, setPlaying] = useState(true);
  const advancing = playing && position < duration;
  const [muted, setMuted] = useState(false);
  const [captions, setCaptions] = useState(false);
  const [options, setOptions] = useState(false);
  const [speed, setSpeed] = useState(1);
  const frame = useRef<HTMLDivElement>(null);
  const initialPosition = useRef(position);
  const update = useRef(updateProfile);
  const isTv = isTvLayout();
  const browserFullscreen = useFullscreenState();
  update.current = updateProfile;

  useEffect(() => {
    if (!playing || position >= duration) return;
    const timer = window.setTimeout(() => setPosition(Math.min(duration, position + speed)), 1000);
    return () => window.clearTimeout(timer);
  }, [playing, position, speed, duration]);

  useEffect(() => {
    update.current(current => ({
      ...current,
      progress: { ...current.progress, [key]: position / duration },
      dismissedContinue: !catchup && position !== initialPosition.current
        ? (current.dismissedContinue ?? []).filter(id => id !== item.id) : current.dismissedContinue,
      history: catchup ? current.history : [item.id, ...current.history.filter(id => id !== item.id)],
    }));
    if (!catchup && position >= duration) onEnded();
  }, [position, duration, key, item.id, catchup]);

  function back() {
    if (document.fullscreenElement) void document.exitFullscreen()?.catch(() => {});
    go(catchup ? catchupReturnPath(route) : youtube ? 'youtube' : `${item.kind === 'Movies' ? 'movies' : 'series'}/${item.id}`);
  }
  function seek(delta: number) { setPosition(Math.max(0, Math.min(duration, position + delta))); }
  const queue = [...new Set([item.id, 'light', 'discovery-video', 'calculus', 'slow'])].slice(0, 4).map(getMedia);

  if (!youtube) {
    return <div ref={frame} className={`player player-overlay ${mode}`}>
      <PlaybackOverlay
        title={item.title}
        episode={episode}
        subtitle={catchup ? <small className="accent"><MaterialIcon name="history" className="inline-icon" />CATCH-UP · {Number(route[3] ?? 5) === 5 ? 'Mon Dec 7' : dates[Number(route[3])]} · {times[index]}</small> : undefined}
        headerRight={catchup ? <Button onClick={() => go(`live/${item.id}/play`)}>Go live</Button> : undefined}
        footerTitle={catchup ? title : undefined}
        surfaceColor={catchup ? item.color : '#3c263a'}
        playing={advancing}
        onTogglePlay={() => { if (position === duration) setPosition(0); setPlaying(!advancing); }}
        muted={muted}
        onToggleMute={() => setMuted(!muted)}
        onBack={back}
        seekable
        position={position}
        duration={duration}
        onSeekTo={setPosition}
        onSeekBy={seek}
        captions={captions}
        onToggleCaptions={() => setCaptions(!captions)}
        speed={speed}
        onChangeSpeed={setSpeed}
        isFullscreen={browserFullscreen}
        onFullscreen={() => toggleBrowserFullscreen(frame.current)}
        isTv={isTv}
        autoFocusPlay
        onCycle={episode ? direction => {
          const next = adjacentEpisode(item, episode, direction);
          if (next) go(`video/${item.id}/${next}`, true);
        } : undefined}
      />
    </div>;
  }

  return <div ref={frame} className={`player ${mode} ${showQueue ? 'with-queue' : ''}`}>
    <header><div><h1><IconButton label="Back" onClick={back}><ChevronLeft /></IconButton>{item.title}</h1>
      <small>YouTube · {item.category}</small></div>
      {showQueue && <small className="good"><MaterialIcon name="circle" className="status-dot" />Phone connected · Living Room TV</small>}
    </header>
    <div className="player-content"><div className="video-surface" style={{ backgroundColor: item.color }}>
      {captions && <span className="caption">[Simulated playback]</span>}
    </div>{showQueue && <aside className="panel phone-queue"><h2>Up next</h2><small>Added from phone</small>
      {queue.map((video, i) => <button key={video.id} className={i === 0 ? 'selected' : ''} onClick={() => go(`youtube-player/${video.id}`)}><Artwork item={video} /><span><strong>{video.title}</strong><small>{video.category} · {i === 0 ? 'Playing now' : clock(video.seconds ?? 0)}</small></span></button>)}
      <Button onClick={() => setState(current => ({ ...current, paired: false }))}>Disconnect phone</Button>
    </aside>}</div>
    <footer>
      <input className="seek" type="range" aria-label="Playback position" min="0" max={duration} value={position} onChange={event => setPosition(Number(event.target.value))} style={{ background: `linear-gradient(to right, var(--accent) ${position / duration * 100}%, var(--line) 0)` }} />
      <div className="playback-controls">
        <IconButton label={advancing ? 'Pause' : 'Play'} onClick={() => { if (position === duration) setPosition(0); setPlaying(!advancing); }}>{advancing ? <Pause /> : <Play />}</IconButton>
        <Button aria-label="Back 10 seconds" onClick={() => seek(-10)}><RotateCcw />10</Button>
        <Button aria-label="Forward 10 seconds" onClick={() => seek(10)}><RotateCw />10</Button>
        <span className="playback-time">{clock(position)} / {clock(duration)}</span>
        <IconButton label="Playback settings" onClick={() => setOptions(!options)}><Settings /></IconButton>
        {!isTv && <IconButton label={browserFullscreen ? 'Exit fullscreen' : 'Fullscreen'} onClick={() => toggleBrowserFullscreen(frame.current)}>{browserFullscreen ? <Minimize /> : <Maximize />}</IconButton>}
        {options && <select aria-label="Playback speed" value={speed} onChange={event => setSpeed(Number(event.target.value))}><option value={.5}>0.5×</option><option value={1}>1×</option><option value={1.5}>1.5×</option><option value={2}>2×</option></select>}
      </div>
    </footer>
  </div>;
}
