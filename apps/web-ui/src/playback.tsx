import { useEffect, useRef, useState, type MouseEvent } from 'react';
import { Captions, ChevronLeft, ChevronRight, History, Maximize, Minimize, Pause, Play, RotateCcw, RotateCw, Settings, Volume2, VolumeX } from 'lucide-react';
import { channels, clock, getMedia, recorded, times, type Media } from './catalog';
import type { Aspect, PlayerState } from './contracts';
import { isDirectionalSelection, useBackLayer, usePlaybackFocus, useViewState } from './navigation';
import { isTv, usePlayback } from './platform';
import { createSegmentSkipper, normalizeSegments } from './segments';
import { Categories, useBrowse } from './library';
import { matches, useSession } from './session';
import { Artwork, Button, DownloadGlyph, Empty, Favorite, Filter, Heading, IconButton, MaterialIcon, Meter, PlaybackProgress, Row } from './ui';

function fullscreen(element: HTMLElement | null) {
  if (document.fullscreenElement) void document.exitFullscreen()?.catch(() => {});
  else void element?.requestFullscreen?.().catch(() => {});
}

// The same DOM button survives the native fullscreen layout change.
function useTvFullscreen() {
  const [full, setFull] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  function exitFullscreen() {
    setFull(false);
    opener.current?.focus({ preventScroll: true });
    opener.current = null;
  }
  function toggle(button: HTMLButtonElement) {
    if (full) exitFullscreen();
    else {
      opener.current = button;
      setFull(true);
    }
  }
  return { full, exitFullscreen, toggle };
}

const fixtureSegments = [{ startMs: 8_000, endMs: 10_500 }, { startMs: 10_000, endMs: 13_000 }];

type NativePlayback = NonNullable<ReturnType<typeof usePlayback>>;

function PlaybackStatus({ native }: { native: NativePlayback }) {
  const { state, send } = native;
  if (state.status === 'error') return <div className="tv-status" role="alert">{state.error}<Button onClick={() => send({ type: 'retry' })}>Retry</Button></div>;
  return <PlaybackProgress state={state} />;
}

function PlayOptions({ native }: { native: NativePlayback }) {
  const { state, send } = native;
  return <div className="tv-player-options" data-focus-zone>
    <label>Speed<select aria-label="Playback speed" value={state.rate} onChange={event => send({ type: 'setRate', value: Number(event.target.value) })}>
      <option value={.5}>0.5×</option><option value={1}>1×</option><option value={1.5}>1.5×</option><option value={2}>2×</option>
    </select></label>
    <label>Audio<select aria-label="Audio track" disabled={!state.audio.length} value={state.audio.find(track => track.selected)?.id ?? ''}
      onChange={event => send({ type: 'selectAudioTrack', id: event.target.value || null })}>
      <option value="">Auto</option>{state.audio.map(track => <option value={track.id} key={track.id}>{track.label}</option>)}
    </select></label>
    <label>Subtitles<select aria-label="Subtitle track" disabled={!state.subtitles.length} value={state.subtitles.find(track => track.selected)?.id ?? ''}
      onChange={event => send({ type: 'selectSubtitleTrack', id: event.target.value || null })}>
      <option value="">Off</option>{state.subtitles.map(track => <option value={track.id} key={track.id}>{track.label}</option>)}
    </select></label>
    <label>Aspect<select aria-label="Aspect ratio" value={state.aspect} onChange={event => send({
      type: 'setAspect', value: event.target.value as Aspect,
    })}><option value="fit">Fit</option><option value="fill">Stretch</option><option value="zoom">Zoom</option></select></label>
  </div>;
}

export function Live() {
  const { route, go, open, profile, favorite } = useSession();
  const { tools, category, setCategory, items: available, list } = useBrowse('Live TV');
  const selected = getMedia(route[1] ?? 'sky');
  const channel = selected.kind === 'Live TV' ? selected : getMedia('sky');
  const [playing, setPlaying] = useState(true);
  const [muted, setMuted] = useState(false);
  const video = useRef<HTMLDivElement>(null);
  const { full, exitFullscreen, toggle: toggleTvFullscreen } = useTvFullscreen();
  const [options, setOptions] = useState(false);
  const optionsButton = useRef<HTMLButtonElement>(null);
  const native = usePlayback('live', channel.id, video, full);
  useBackLayer(options || full, () => {
    if (options) {
      setOptions(false);
      optionsButton.current?.focus({ preventScroll: true });
    } else exitFullscreen();
  });
  function toggleFullscreen(event: MouseEvent<HTMLButtonElement>) {
    toggleTvFullscreen(event.currentTarget);
  }
  const activePlayback = native ? native.state.playWhenReady && !['ended', 'error'].includes(native.state.status) : playing;
  const isMuted = native?.state.muted ?? muted;
  return <div className="live-page"><Heading title="Live TV">{tools}</Heading>
    <div className="live-layout">
      <Categories section="Live TV" value={category} change={setCategory} />
      <section className={`panel channel-list ${list ? 'compact-channels' : ''}`}><h3>{category} {category === 'All Channels' && '(684)'}</h3>
        {available.length ? available.map(item => <div key={item.id} className={`channel-row ${channel.id === item.id ? 'selected' : ''}`}>
          <button onFocus={() => { if (!native) open(item); }} onClick={event => { open(item); setPlaying(true); if (!native) toggleTvFullscreen(event.currentTarget); }}>
            <small>{String(channels.indexOf(item) + 1).padStart(3, '0')}</small><b>{item.logo || <MaterialIcon name="crop_16_9" />}</b><span>{item.title}{item.catchup && <small className="accent"><MaterialIcon name="history" className="inline-icon" />Catch-up</small>}</span>
          </button><Favorite title={item.title} active={profile.favorites.includes(item.id)} action={() => favorite(item.id)} />
        </div>) : <Empty />}
      </section>
      <section className="live-preview">
        <div ref={video} className={`live-video ${native ? 'native-video' : ''} ${full ? 'tv-fullscreen' : ''}`}>
          <span className="live-badge">LIVE</span>
          {native && <PlaybackStatus native={native} />}
          {options && native && <div className="live-options"><PlayOptions native={native} /></div>}
          {(native || full) && <div data-focus-zone>
            <IconButton label={activePlayback ? 'Pause live TV' : 'Play live TV'} onClick={() => native ? native.send({ type: activePlayback ? 'pause' : 'play' }) : setPlaying(!playing)}>{activePlayback ? <Pause /> : <Play />}</IconButton>
            <IconButton label={isMuted ? 'Unmute' : 'Mute'} onClick={() => native ? native.send({ type: 'setMute', value: !isMuted }) : setMuted(!muted)}>{isMuted ? <VolumeX /> : <Volume2 />}</IconButton>
            {native && <IconButton ref={optionsButton} label="Live playback settings" aria-expanded={options} onClick={() => setOptions(!options)}><Settings /></IconButton>}
            <IconButton label={full ? 'Exit fullscreen' : 'Fullscreen'} onClick={toggleFullscreen}>{full ? <Minimize /> : <Maximize />}</IconButton>
          </div>}
        </div>
        <div className="live-title"><h2>{channel.title}</h2>{channel.catchup && <Button onClick={() => go(`catchup/${channel.id}`)}><History />Catch-up</Button>}</div>
        <p className="muted">{channel.id === 'sky' ? 'Premier League: Man City vs Liverpool' : 'Now playing · Live programming'}</p>
        <div className="epg-progress"><span>14:00 – 16:00</span><Meter value={.68} /><span className="accent">Live</span></div>
        <h3>Upcoming programs</h3>
        {['Premier League Highlights', 'Football Today', 'EFL: Leicester vs Leeds', 'The Locker Room'].map((name, i) => <div className="epg-row" key={name}><span>{['16:00 – 17:00', '17:00 – 18:00', '18:00 – 20:00', '20:00 – 21:00'][i]}</span>{channel.id === 'sky' ? name : ['Afternoon update', 'Today on TV', 'Evening program', 'Late edition'][i]}</div>)}
      </section>
    </div>
  </div>;
}

const dates = ['Wed 2', 'Thu 3', 'Fri 4', 'Sat 5', 'Sun 6', 'Mon 7', 'Today'];
export function Catchup() {
  const { route, go, back, visible, profile, favorite, download } = useSession();
  const channel = getMedia(route[1] ?? 'sky');
  const [day, setDay] = useViewState('day', 5);
  const [text, setText] = useViewState('catchup-filter', '');
  const available = channels.filter(item => item.catchup && visible(item) && matches(item.title, text));
  return <><Heading title="Live TV / Catch-up" back={() => { if (!back()) go(`live/${channel.id}`); }}><Button onClick={() => go(`live/${channel.id}`)}>Go to live TV</Button></Heading>
    <div className="catch-layout"><aside className="panel catch-channels"><h3>Catch-up channels</h3><small>Only channels with recordings</small>
      <Filter label="Filter channels..." value={text} change={setText} />
      {available.length ? available.map(item => <div className={item.id === channel.id ? 'selected' : ''} key={item.id}><Row selectOnFocus selected={item.id === channel.id} focusId={'catchup:' + item.id} title={item.title} detail="Catch-up available" open={() => go(`catchup/${item.id}`, isDirectionalSelection())} trailing={<Favorite title={item.title} active={profile.favorites.includes(item.id)} action={() => favorite(item.id)} />} /></div>) : <Empty />}
    </aside><section className="panel guide"><h2>{channel.title}</h2><p className="accent"><MaterialIcon name="history" className="inline-icon" />Catch-up available · Up to 7 days (example)</p>
      <div className="dates"><IconButton label="Previous day" disabled={day === 0} onClick={() => setDay(day - 1)}><ChevronLeft /></IconButton>
        {dates.map((date, index) => <Button selectOnFocus key={date} primary={index === day} aria-pressed={index === day} onClick={() => setDay(index)}>{date}</Button>)}
        <IconButton label="Next day" disabled={day === dates.length - 1} onClick={() => setDay(day + 1)}><ChevronRight /></IconButton>
      </div>
      <h3>{['Wednesday, Dec 2', 'Thursday, Dec 3', 'Friday, Dec 4', 'Saturday, Dec 5', 'Sunday, Dec 6', 'Monday, Dec 7', 'Today'][day]} · Recorded programs</h3>
      {recorded.map((title, index) => <div className="catchup-program" key={title}>
        <button className={`program ${index === 3 && day === 5 ? 'selected' : ''}`} aria-label={`Watch ${title}`} title={`Watch ${title}`}
          onClick={() => go(`catch-player/${channel.id}/${index}/${day}`)}>
          <span>{times[index]}</span><strong>{title}</strong><span className="accent"><Play fill="currentColor" aria-hidden="true" /></span>
        </button>
        <IconButton className="detail-icon-action" label={`Download ${title}`} onClick={() =>
          download({ ...channel, title }, `catch-${channel.id}-${index}-${day}`, `Catch-up · ${title} · ${dates[day]} · ${times[index]}`)}>
          <DownloadGlyph />
        </IconButton>
      </div>)}
      <small>Recording availability and retention are provided by your portal.</small>
    </section></div></>;
}

export function Player({ mode }: { mode: 'video' | 'catch-player' | 'youtube-player' }) {
  const { route, go, back, state, setState, profile, updateProfile, favorite } = useSession();
  const item = getMedia(route[1] ?? 'stranger');
  const catchup = mode === 'catch-player';
  const youtube = mode === 'youtube-player';
  const showQueue = youtube && state.paired;
  const index = Number(route[2] ?? 3);
  const title = catchup ? recorded[index] ?? recorded[3] : item.title;
  const simulatedDuration = catchup ? ([1, 2, 1, 2, 1, 2, 1, 2][index] ?? 2) * 3600 : item.seconds ?? 3000;
  const episode = !catchup && !youtube ? route[2] : undefined;
  const key = catchup ? `catch-${item.id}-${index}-${route[3] ?? 5}` : item.id;
  const [simulatedPosition, setPosition] = useState(() => {
    const progress = profile.progress[key] ?? (catchup && index === 3 ? .38 : 0);
    return progress >= 1 ? 0 : Math.round(progress * simulatedDuration);
  });
  const [playing, setPlaying] = useState(true);
  const [muted, setMuted] = useState(false);
  const [captions, setCaptions] = useState(false);
  const [options, setOptions] = useState(false);
  const [speed, setSpeed] = useState(1);
  const frame = useRef<HTMLDivElement>(null);
  const video = useRef<HTMLDivElement>(null);
  const optionsButton = useRef<HTMLButtonElement>(null);
  const { full, exitFullscreen, toggle: toggleTvFullscreen } = useTvFullscreen();
  const [skipTestSegments, setSkipTestSegments] = useState(false);
  const [undoSegment, setUndoSegment] = useState<number | null>(null);
  const skipper = useRef<ReturnType<typeof createSegmentSkipper> | null>(null);
  const checkpoint = useRef({ positionMs: 0, durationMs: 0, playedMs: 0, savedAt: 0, lastTick: Date.now(), playing: false });
  const resumeKey = route.join('/');
  const update = useRef(updateProfile);
  update.current = updateProfile;

  function saveProgress() {
    const value = checkpoint.current;
    if (!value.durationMs || !value.playedMs) return;
    const progress = value.positionMs / value.durationMs;
    const resumeMs = progress >= .9 ? 0 : value.positionMs;
    const remember = !catchup && value.playedMs >= 30_000;
    update.current(current => ({
      ...current,
      fixtureResume: { ...current.fixtureResume, [resumeKey]: resumeMs },
      progress: { ...current.progress, [key]: progress },
      history: remember ? [item.id, ...current.history.filter(id => id !== item.id)] : current.history,
    }));
    value.savedAt = value.playedMs;
  }

  const native = usePlayback(mode, item.id, video, full, profile.fixtureResume?.[resumeKey] ?? 0, value => {
    const checkpointState = checkpoint.current;
    const now = Date.now();
    if (checkpointState.playing && value.status === 'playing') {
      checkpointState.playedMs += Math.min(now - checkpointState.lastTick, 1000);
    }
    checkpointState.playing = value.status === 'playing';
    checkpointState.lastTick = now;
    checkpointState.positionMs = value.positionMs;
    checkpointState.durationMs = value.durationMs;
    if (checkpointState.playedMs - checkpointState.savedAt >= 10_000 || value.status === 'ended') saveProgress();
  });
  const actual = native?.state;
  const duration = actual ? actual.durationMs / 1000 : simulatedDuration;
  const position = actual ? actual.positionMs / 1000 : simulatedPosition;
  const advancing = actual ? actual.playWhenReady && !['ended', 'error'].includes(actual.status) : playing && position < duration;
  const seekable = actual?.seekable ?? true;
  const isMuted = actual?.muted ?? muted;
  const captionOn = actual ? actual.subtitles.some(track => track.selected) : captions;
  const previewOnly = isTv && youtube;

  useEffect(() => {
    if (!skipTestSegments || !actual?.seekable || !actual.durationMs) {
      skipper.current = null;
      return;
    }
    skipper.current = createSegmentSkipper(normalizeSegments(fixtureSegments, actual.durationMs));
  }, [skipTestSegments, actual?.seekable, actual?.durationMs]);
  useEffect(() => {
    if (!native || !actual) return;
    const segment = skipper.current?.sample(actual.positionMs, actual.status === 'playing');
    if (segment) {
      native.send({ type: 'seekTo', value: segment.endMs });
      setUndoSegment(segment.startMs);
    }
  }, [actual]);

  useEffect(() => {
    if (!isTv || youtube) return;
    return () => saveProgress();
  }, []);

  useEffect(() => {
    if (actual || previewOnly || !playing || position >= duration) return;
    const timer = window.setTimeout(() => setPosition(Math.min(duration, position + speed)), 1000);
    return () => window.clearTimeout(timer);
  }, [actual, playing, position, speed, duration, previewOnly]);

  useEffect(() => {
    if (actual || previewOnly) return;
    update.current(current => ({
      ...current,
      progress: { ...current.progress, [key]: position / duration },
      history: catchup ? current.history : [item.id, ...current.history.filter(id => id !== item.id)],
    }));
  }, [actual, position, duration, key, item.id, catchup, previewOnly]);

  function dismissOptions() {
    setOptions(false);
    optionsButton.current?.focus({ preventScroll: true });
  }
  useBackLayer(options || full, () => options ? dismissOptions() : exitFullscreen());
  function leave() {
    if (options) { dismissOptions(); return; }
    if (full) { exitFullscreen(); return; }
    if (!back()) go(catchup ? `catchup/${item.id}` : youtube ? 'youtube' : `${item.kind === 'Movies' ? 'movies' : 'series'}/${item.id}`);
  }
  function toggleFullscreen(event: MouseEvent<HTMLButtonElement>) {
    if (native) toggleTvFullscreen(event.currentTarget);
    else fullscreen(frame.current);
  }
  function seek(delta: number) {
    if (native) native.send({ type: 'seekBy', value: delta * 1000 });
    else setPosition(Math.max(0, Math.min(duration, position + delta)));
  }
  function togglePlaying() {
    if (native) native.send({ type: advancing ? 'pause' : 'play' });
    else {
      if (position === duration) setPosition(0);
      setPlaying(!advancing);
    }
  }
  function toggleCaptions() {
    if (native) native.send({ type: 'selectSubtitleTrack', id: captionOn ? null : actual?.subtitles[0]?.id ?? null });
    else setCaptions(!captions);
  }
  const queue = [...new Set([item.id, 'light', 'discovery-video', 'calculus', 'slow'])].slice(0, 4).map(getMedia);

  const navigatePlayback = usePlaybackFocus();
  return <div ref={frame} onKeyDown={navigatePlayback} className={`player ${mode} ${showQueue ? 'with-queue' : ''} ${full ? 'tv-fullscreen' : ''}`}>
    <header><div><h1><IconButton label="Back" tabIndex={-1} onClick={leave}><ChevronLeft /></IconButton>{item.title}{episode && <span>{episode}</span>}</h1>
      {catchup && <small className="accent"><MaterialIcon name="history" className="inline-icon" />CATCH-UP · {Number(route[3] ?? 5) === 5 ? 'Mon Dec 7' : dates[Number(route[3])]} · {times[index]}</small>}
      {youtube && <small>YouTube · {item.category}</small>}</div>
      {catchup ? <Button onClick={() => go(`live/${item.id}`)}>Go live</Button> : youtube ? (showQueue && <small className="good"><MaterialIcon name="circle" className="status-dot" />Phone connected · Living Room TV</small>) : <div className="tools">
        <IconButton label="Captions" disabled={!!actual && !actual.subtitles.length} aria-pressed={captionOn} onClick={toggleCaptions}><Captions /></IconButton>
        <IconButton label={isMuted ? 'Unmute' : 'Mute'} onClick={() => native ? native.send({ type: 'setMute', value: !isMuted }) : setMuted(!muted)}>{isMuted ? <VolumeX /> : <Volume2 />}</IconButton>
        <IconButton label={full ? 'Exit fullscreen' : 'Fullscreen'} onClick={toggleFullscreen}>{full ? <Minimize /> : <Maximize />}</IconButton>
      </div>}
    </header>
    <div className="player-content"><div ref={video} className={`video-surface ${native ? 'native-video' : ''}`}
      style={native ? undefined : { backgroundColor: catchup || youtube ? item.color : '#3c263a' }}>
      {native && <PlaybackStatus native={native} />}
      {previewOnly && <p className="tv-status">YouTube playback is unavailable in this fixture build.</p>}
      {!native && captions && <span className="caption">[Simulated playback]</span>}
    </div>{showQueue && <aside className="panel phone-queue"><h2>Up next</h2><small>Added from phone</small>
      {queue.map((video, i) => <button key={video.id} className={i === 0 ? 'selected' : ''} onClick={() => go(`youtube-player/${video.id}`)}><Artwork item={video} /><span><strong>{video.title}</strong><small>{video.category} · {i === 0 ? 'Playing now' : clock(video.seconds ?? 0)}</small></span></button>)}
      <Button onClick={() => setState(current => ({ ...current, paired: false }))}>Disconnect phone</Button>
    </aside>}</div>
    {!previewOnly && <footer>
      {catchup && <h2>{title}</h2>}
      <input className="seek" type="range" aria-label="Playback position" min={(actual?.seekableRange?.startMs ?? 0) / 1000} max={(actual?.seekableRange?.endMs ?? 0) / 1000 || duration || 1} step="any" disabled={!seekable} value={position}
        onKeyDown={event => {
          if (!native || !['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
          event.preventDefault();
          seek(event.key === 'ArrowLeft' ? -5 : 5);
        }}
        onChange={event => native ? native.send({ type: 'seekTo', value: Number(event.target.value) * 1000 }) : setPosition(Number(event.target.value))}
        style={{ background: `linear-gradient(to right, var(--accent) ${duration ? position / duration * 100 : 0}%, var(--line) 0)` }} />
      <div className="playback-controls">
        <IconButton label={advancing ? 'Pause' : 'Play'} onClick={togglePlaying}>{advancing ? <Pause /> : <Play />}</IconButton>
        <Button aria-label="Back 10 seconds" disabled={!seekable} onClick={() => seek(-10)}><RotateCcw />{mode !== 'video' && '10'}</Button>
        <Button aria-label="Forward 10 seconds" disabled={!seekable} onClick={() => seek(10)}>{mode !== 'video' && '10'}<RotateCw /></Button>
        <span className="playback-time">{clock(position)} / {clock(duration)}</span>
        {youtube && <Favorite title={item.title} active={profile.favorites.includes(item.id)} action={() => favorite(item.id)} />}
        {(!catchup || native) && <IconButton ref={optionsButton} label="Playback settings" aria-expanded={options} onClick={() => setOptions(!options)}><Settings /></IconButton>}
        <IconButton label={full ? 'Exit fullscreen' : 'Fullscreen'} onClick={toggleFullscreen}>{full ? <Minimize /> : <Maximize />}</IconButton>
        {options && !native && <select aria-label="Playback speed" value={speed} onChange={event => setSpeed(Number(event.target.value))}><option value={.5}>0.5×</option><option value={1}>1×</option><option value={1.5}>1.5×</option><option value={2}>2×</option></select>}
      </div>
      {options && native && <div className="tv-player-options-row">
        <PlayOptions native={native} />
        <Button aria-pressed={skipTestSegments} onClick={() => {
          setUndoSegment(null);
          setSkipTestSegments(!skipTestSegments);
        }}>Skip test segment</Button>
      </div>}
      {undoSegment !== null && <Button className="undo-segment" onClick={() => {
        const start = skipper.current?.undo(undoSegment);
        if (start !== undefined) native?.send({ type: 'seekTo', value: start });
        setUndoSegment(null);
      }}>Undo segment skip</Button>}
    </footer>}
  </div>;
}
