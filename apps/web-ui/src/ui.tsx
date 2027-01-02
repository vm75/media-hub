import { createContext, useCallback, useContext, useState, useEffect, useLayoutEffect, useRef, useSyncExternalStore, type ButtonHTMLAttributes, type CSSProperties, type MouseEvent, type KeyboardEvent, type ReactNode, type Ref, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { ChevronLeft, ChevronRight, Eye, Clapperboard, Film, Heart, Play, RefreshCw, Search, Tv, X } from 'lucide-react';
import { clock, type Media } from './catalog';
import type { PlayerState } from './contracts';
import { isTv } from './platform';
import { version } from '../package.json';
import logoUrl from './logo.png';

export function RefreshIndicator({ label = 'Refreshing results' }: { label?: string }) {
  return <span className="refresh-indicator" role="status" aria-label={label} title={label}><RefreshCw size={14} aria-hidden="true" /></span>;
}

export function PlaybackProgress({ state }: { state: PlayerState }) {
  if (state.status !== 'loading' && state.status !== 'buffering') return null;
  const label = state.androidCompatibility ? 'Opening with Android compatibility playback…'
    : state.localConversion ? 'Converting on this device…'
    : state.status === 'loading' ? 'Loading…' : 'Buffering…';
  return <div className="tv-status" role="status">{label}</div>;
}

const mobileMediaQuery = '(max-width: 650px)';

function subscribeMobile(listener: () => void) {
  if (typeof window === 'undefined' || !window.matchMedia) return () => {};
  const media = window.matchMedia(mobileMediaQuery);
  media.addEventListener('change', listener);
  return () => media.removeEventListener('change', listener);
}

function getMobileSnapshot() {
  if (isTv || document.documentElement.classList.contains('tv')) return false;
  return typeof window !== 'undefined' && !!window.matchMedia?.(mobileMediaQuery).matches;
}

/** Reports whether the current browser viewport is in compact mobile mode. */
export function useIsMobile() {
  return useSyncExternalStore(subscribeMobile, getMobileSnapshot, () => false);
}

function MobileHeaderTitle({ title, fallback }: { title: string; fallback?: string }) {
  const hostRef = useRef<HTMLHeadingElement>(null);
  const measureRef = useRef<HTMLSpanElement>(null);
  const [fits, setFits] = useState(true);
  useLayoutEffect(() => {
    const host = hostRef.current;
    const measure = measureRef.current;
    if (!fallback || !host || !measure) {
      setFits(true);
      return;
    }
    const update = () => {
      const style = getComputedStyle(host);
      const pad = (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
      const available = host.clientWidth - pad;
      setFits(measure.scrollWidth <= available + 0.5);
    };
    update();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(update);
    observer.observe(host);
    return () => observer.disconnect();
  }, [title, fallback]);
  const text = !fits && fallback ? fallback : title;
  return <>
    <h1 ref={hostRef} className="mobile-page-title" title={text}>{text}</h1>
    {fallback && <span className="measure-clip" aria-hidden="true">
      <span ref={measureRef} className="mobile-page-title-measure">{title}</span>
    </span>}
  </>;
}

export function SidebarBrand({ children, mobileTitle, mobileTitleFallback }: { children?: ReactNode; mobileTitle?: string; mobileTitleFallback?: string }) {
  const isMobile = useIsMobile();
  return <div className="sidebar-brand">
    <img className="brand-logo" src={logoUrl} alt="" />
    <div className="brand-title"><strong>Media Hub</strong><small className="brand-version">v{version}</small></div>
    {isMobile && mobileTitle && <MobileHeaderTitle title={mobileTitle} fallback={mobileTitleFallback} />}
    {children}
  </div>;
}

export function Button({ primary, selectOnFocus, ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { primary?: boolean; selectOnFocus?: boolean; ref?: Ref<HTMLButtonElement> }) {
  return <button type="button" data-navigation={selectOnFocus ? 'select-on-focus' : undefined} onMouseDown={props.tabIndex === -1 ? event => event.preventDefault() : undefined} {...props} onClick={event => {
    if (props['aria-disabled'] === true || props['aria-disabled'] === 'true') { event.preventDefault(); return; }
    props.onClick?.(event);
  }} className={`button ${primary ? 'selected' : ''} ${props.className ?? ''}`} />;
}

export function HoldButton({ onHold, onClick, ...props }: Parameters<typeof Button>[0] & { onHold?: () => void }) {
  const handlers = useHoldAction(onClick, onHold);
  return <Button {...props} {...handlers} />;
}

export function IconButton({ label, children, ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { label: string; ref?: Ref<HTMLButtonElement> }) {
  return <Button {...props} className={`icon-button ${props.className ?? ''}`} aria-label={label} title={label} data-action-label={label}>{children}</Button>;
}

const materialPaths = {
  download: 'M5 20h14v-2H5v2zM19 9h-4V3H9v6H5l7 7 7-7z',
  playlist_add: 'M14 10H2v2h12v-2zm0-4H2v2h12V6zm0 8H2v2h12v-2zm8-1v2h-4v4h-2v-4h-4v-2h4V7h2v4h4z',
  history: 'M13 3a9 9 0 0 0-9 9H1l4 4 4-4H6a7 7 0 1 1 2.05 4.95l-1.42 1.42A9 9 0 1 0 13 3zm-1 5v5l4.25 2.52.77-1.28-3.52-2.09V8z',
  person: 'M12 12c2.21 0 4-1.79 4-4s-1.79-4-4-4-4 1.79-4 4 1.79 4 4 4zm0 2c-2.67 0-8 1.34-8 4v2h16v-2c0-2.66-5.33-4-8-4z',
  check_box: 'M19 3H5c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h14c1.1 0 2-.9 2-2V5c0-1.1-.9-2-2-2zm-9 14-5-5 1.41-1.41L10 14.17l7.59-7.58L19 8l-9 9z',
  check_box_outline_blank: 'M19 5v14H5V5h14m0-2H5c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h14c1.1 0 2-.9 2-2V5c0-1.1-.9-2-2-2z',
  pause: 'M6 5h4v14H6zm8 0h4v14h-4z',
  play_arrow: 'M8 5v14l11-7z',
  close: 'M19 6.41 17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z',
  refresh: 'M17.65 6.35A7.95 7.95 0 0 0 12 4a8 8 0 1 0 7.93 9h-2.02A6 6 0 1 1 12 6c1.66 0 3.14.69 4.22 1.78L13 11h7V4l-2.35 2.35z',
  crop_16_9: 'M3 5v14h18V5H3zm16 12H5V7h14v10z',
  arrow_upward: 'M4 12l1.41 1.41L11 7.83V20h2V7.83l5.59 5.58L20 12l-8-8-8 8z',
  arrow_downward: 'M20 12l-1.41-1.41L13 16.17V4h-2v12.17l-5.59-5.58L4 12l8 8 8-8z',
  radio_button_checked: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zm0 15a5 5 0 1 1 0-10 5 5 0 0 1 0 10z',
  radio_button_unchecked: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zm0 18a8 8 0 1 1 0-16 8 8 0 0 1 0 16z',
} as const;
export type MaterialIconName = keyof typeof materialPaths | 'circle';

export function MaterialIcon({ name, className = '' }: { name: MaterialIconName; className?: string }) {
  return <svg className={`material-icon ${className}`} viewBox="0 0 24 24" aria-hidden="true" focusable="false">
    {name === 'circle' ? <circle cx="12" cy="12" r="6" /> : <path d={materialPaths[name]} />}
  </svg>;
}

export function DownloadGlyph() { return <MaterialIcon name="download" />; }
export function RecordGlyph() { return <svg className="material-icon recording-glyph" data-icon="record" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><circle cx="12" cy="12" r="7" fill="#ef5350" /></svg>; }
export function StopRecordingGlyph() { return <svg className="material-icon recording-glyph" data-icon="stop-recording" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><rect x="5" y="5" width="14" height="14" rx="1" fill="#ef5350" /></svg>; }
export function WatchNextGlyph() { return <MaterialIcon name="playlist_add" />; }

export function Filter({ label, value, change, autoFocus, onClose }: {
  label: string; value: string; change: (value: string) => void; autoFocus?: boolean; onClose?: () => void;
}) {
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (autoFocus) inputRef.current?.focus();
  }, [autoFocus]);
  return <div className="filter">
    <label className="filter-field"><Search size={16} /><input ref={inputRef} aria-label={label.replace(/…|\.\.\./g, '')} type="search" placeholder={label}
      value={value} onChange={event => change(event.target.value)}
      onKeyDown={event => {
        if (event.key === 'Escape' && onClose) {
          event.preventDefault();
          event.stopPropagation();
          onClose();
        }
      }} /></label>
    {onClose && <IconButton className="filter-close" label="Close search" onClick={onClose}><X size={16} /></IconButton>}
  </div>;
}

export function Heading({ title, children, back, subtitle, browseToolbar, hideSubtitleOnMobile }: {
  title: string; children?: ReactNode; back?: () => void; subtitle?: string; browseToolbar?: boolean | 'results' | 'heading'; hideSubtitleOnMobile?: boolean;
}) {
  const isMobile = useIsMobile();
  const visibleSubtitle = isMobile && hideSubtitleOnMobile ? undefined : subtitle;
  if (isMobile && !back && !visibleSubtitle && !children) return null;
  const toolsAttr = browseToolbar === true ? '' : browseToolbar === 'results' ? 'results' : undefined;
  if (isMobile) {
    return <header className={`heading ${back ? 'with-back mobile-back-only' : 'mobile-tools-only'}`} data-browse-toolbar={browseToolbar === 'heading' ? '' : undefined}>
      {(back || visibleSubtitle) && <div>
        {back && <Button className="mobile-back-button" aria-label="Back" onClick={back}><ChevronLeft />Back</Button>}
        {visibleSubtitle && <p className="muted">{visibleSubtitle}</p>}
      </div>}
      {children && <div className="tools" data-browse-toolbar={toolsAttr}>{children}</div>}
    </header>;
  }
  return <header className={`heading ${back ? 'with-back' : ''}`} data-browse-toolbar={browseToolbar === 'heading' ? '' : undefined}><div>
    <h1>{back && <IconButton label="Back" onClick={back}><ChevronLeft /></IconButton>}{title}</h1>
    {visibleSubtitle && <p className="muted">{visibleSubtitle}</p>}
  </div>{children && <div className="tools" data-browse-toolbar={toolsAttr}>{children}</div>}</header>;
}

/** Responsive tab bar that fits on one row or switches to a dropdown select on narrow screens. */
export function Tabs({ options, value, change, label = 'Filter view' }: {
  options: readonly (string | [string, string])[]; value: string; change: (value: string) => void; label?: string;
}) {
  const isMobile = useIsMobile();
  const hostRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const [fitsRow, setFitsRow] = useState(true);
  const normalized = options.map(option => (typeof option === 'string' ? [option, option] : option) as [string, string]);
  const signature = normalized.map(([key, text]) => `${key}:${text}`).join('|');

  useLayoutEffect(() => {
    if (!isMobile) {
      setFitsRow(false);
      return;
    }
    const host = hostRef.current;
    const measure = measureRef.current;
    if (!host || !measure) return;
    const update = () => setFitsRow(measure.scrollWidth <= host.clientWidth + 0.5);
    update();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(update);
    observer.observe(host);
    return () => observer.disconnect();
  }, [isMobile, signature]);

  if (!isMobile) {
    return <div className="tabs">{normalized.map(([key, text]) =>
      <Button selectOnFocus key={key} primary={value === key} aria-pressed={value === key} onClick={() => { if (value !== key) change(key); }}>{text}</Button>
    )}</div>;
  }

  return <div ref={hostRef} className={`tabs-responsive ${fitsRow ? 'fits-row' : 'uses-dropdown'}`}>
    <div className="measure-clip" aria-hidden="true">
      <div ref={measureRef} className="tabs tabs-single-row tabs-measure">
        {normalized.map(([key, text]) => <span key={key} className="button">{text}</span>)}
      </div>
    </div>
    {fitsRow
      ? <div className="tabs tabs-single-row">{normalized.map(([key, text]) =>
        <Button selectOnFocus key={key} primary={value === key} aria-pressed={value === key} onClick={() => { if (value !== key) change(key); }}>{text}</Button>
      )}</div>
      : <select className="tabs-select" aria-label={label} value={value} onChange={event => { if (event.target.value !== value) change(event.target.value); }}>
        {normalized.map(([key, text]) => <option key={key} value={key}>{text}</option>)}
      </select>}
  </div>;
}

function fitDateWindow(widths: number[], current: number, available: number, gap: number): [number, number] {
  if (!widths.length) return [0, -1];
  const safe = Math.max(0, Math.min(current, widths.length - 1));
  let start = safe;
  let end = safe;
  let used = widths[safe];
  let preferRight = true;
  while (true) {
    const canLeft = start > 0 && used + gap + widths[start - 1] <= available;
    const canRight = end < widths.length - 1 && used + gap + widths[end + 1] <= available;
    if (!canLeft && !canRight) break;
    if ((preferRight && canRight) || !canLeft) {
      end += 1;
      used += gap + widths[end];
      preferRight = false;
    } else {
      start -= 1;
      used += gap + widths[start];
      preferRight = true;
    }
  }
  return [start, end];
}

export interface CatchupDayItem {
  key: string;
  short: string;
  focusId?: string;
}

/** Single-row catch-up day strip on mobile that slices days dynamically around the active day. */
export function CatchupDates({ days, currentDay, onSelect, toolbarAttr }: {
  days: readonly CatchupDayItem[]; currentDay: number; onSelect: (index: number) => void; toolbarAttr?: 'results';
}) {
  const isMobile = useIsMobile();
  const hostRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const [range, setRange] = useState<[number, number]>([0, Math.max(0, days.length - 1)]);
  const signature = days.map(day => `${day.key}:${day.short}`).join('|');

  useLayoutEffect(() => {
    if (!isMobile) {
      setRange([0, Math.max(0, days.length - 1)]);
      return;
    }
    const host = hostRef.current;
    const measure = measureRef.current;
    if (!host || !measure) return;
    const update = () => {
      const style = getComputedStyle(host);
      const gap = parseFloat(style.columnGap || style.gap) || 6;
      const children = Array.from(measure.children) as HTMLElement[];
      if (children.length < 3) return;
      const prevWidth = children[0].getBoundingClientRect().width;
      const nextWidth = children[children.length - 1].getBoundingClientRect().width;
      const dayWidths = children.slice(1, -1).map(child => child.getBoundingClientRect().width);
      const available = host.clientWidth - prevWidth - nextWidth - gap * 2;
      setRange(fitDateWindow(dayWidths, currentDay, available, gap));
    };
    update();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(update);
    observer.observe(host);
    return () => observer.disconnect();
  }, [isMobile, currentDay, signature]);

  const [start, end] = isMobile ? range : [0, Math.max(0, days.length - 1)];
  const visible = days.slice(start, end + 1);
  return <div ref={hostRef} className={`dates ${isMobile ? 'dates-mobile' : ''}`} data-browse-toolbar={toolbarAttr}>
    {isMobile && <div className="measure-clip" aria-hidden="true">
      <div ref={measureRef} className="dates-measure">
        <span className="button icon-button"><ChevronLeft /></span>
        {days.map(entry => <span key={entry.key} className="button">{entry.short}</span>)}
        <span className="button icon-button"><ChevronRight /></span>
      </div>
    </div>}
    <IconButton label="Previous day" disabled={currentDay <= 0} onClick={() => onSelect(Math.max(0, currentDay - 1))}><ChevronLeft /></IconButton>
    {visible.map((entry, offset) => {
      const index = start + offset;
      return <Button selectOnFocus key={entry.key} data-focus-id={entry.focusId} primary={index === currentDay} aria-pressed={index === currentDay}
        onClick={() => onSelect(index)}>{entry.short}</Button>;
    })}
    <IconButton label="Next day" disabled={currentDay >= days.length - 1} onClick={() => onSelect(Math.min(days.length - 1, currentDay + 1))}><ChevronRight /></IconButton>
  </div>;
}

export function Meter({ value }: { value: number }) {
  return <div className="meter" aria-hidden="true"><span style={{ width: `${Math.max(0, Math.min(value, 1)) * 100}%` }} /></div>;
}

export function Artwork({ item, progress, badge, watched }: { item: Media; progress?: number; badge?: boolean; watched?: boolean }) {
  return <div className="artwork" style={{ '--art': item.color } as CSSProperties}>
    <span className="artwork-placeholder" aria-hidden="true">{item.kind === 'Live TV' ? <Tv /> : item.kind === 'TV Series' ? <Clapperboard /> : item.kind === 'YouTube' ? <Play /> : <Film />}</span>
    <Thumbnail src={item.artwork} fallback={item.fallbackArtwork} />
    {badge && item.kind === 'YouTube' && item.seconds !== undefined && <span className="duration">{clock(item.seconds)}</span>}
    {watched && <span className="watched-badge" role="img" aria-label="Watched"><Eye size={16} aria-hidden="true" /></span>}
    {progress !== undefined && <Meter value={progress} />}
  </div>;
}

export const ArtworkLoader = createContext<((path: string, signal: AbortSignal) => Promise<Blob>) | undefined>(undefined);

export function Thumbnail({ src, fallback }: { src?: string; fallback?: string }) {
  return <ThumbnailSource key={JSON.stringify([src, fallback])} src={src} fallback={fallback} />;
}

function ThumbnailSource({ src, fallback }: { src?: string; fallback?: string }) {
  const [failed, setFailed] = useState(false);
  const actual = failed ? fallback : src ?? fallback;
  const fail = useCallback(() => setFailed(true), []);
  const onError = !failed && src && fallback ? fail : undefined;
  const load = useContext(ArtworkLoader);
  return actual && load && actual.startsWith('/api/v1/artwork?')
    ? <ServerThumbnail key={actual} src={actual} load={load} onError={onError} />
    : <ThumbnailImage src={actual} onError={onError} />;
}

function ThumbnailImage({ src, onError }: { src?: string; onError?: () => void }) {
  return src ? <img key={src} className="thumbnail" src={src} alt="" loading="lazy" decoding="async"
    onLoad={event => event.currentTarget.classList.add('is-loaded')}
    onError={event => { event.currentTarget.hidden = true; onError?.(); }} /> : null;
}

const thumbnailCallbacks = new WeakMap<Element, () => void>();
let thumbnailObserver: IntersectionObserver | undefined;
function observeThumbnail(element: Element, onVisible: () => void) {
  thumbnailObserver ??= new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      thumbnailObserver?.unobserve(entry.target);
      const run = thumbnailCallbacks.get(entry.target);
      thumbnailCallbacks.delete(entry.target);
      run?.();
    }
  }, { rootMargin: '150px' });
  thumbnailCallbacks.set(element, onVisible);
  thumbnailObserver.observe(element);
  return () => {
    thumbnailObserver?.unobserve(element);
    thumbnailCallbacks.delete(element);
  };
}

type ArtworkLoaderFn = (path: string, signal: AbortSignal) => Promise<Blob>;
type ArtworkRequest={src:string;controller:AbortController;users:number;started:boolean;promise:Promise<string>;resolve:(url:string)=>void;reject:(error:unknown)=>void};
type ArtworkPool={cache:Map<string,{url:string;bytes:number}>;pending:Map<string,ArtworkRequest>;failed:Map<string,number>;active:number;bytes:number;disposed:boolean};
const artworkPools=new WeakMap<ArtworkLoaderFn,ArtworkPool>();
function poolFor(load:ArtworkLoaderFn){
  let pool=artworkPools.get(load);
  if(!pool){pool={cache:new Map(),pending:new Map(),failed:new Map(),active:0,bytes:0,disposed:false};artworkPools.set(load,pool);}
  return pool;
}
export function clearArtworkScope(load?:ArtworkLoaderFn){
  if(!load)return;
  const pool=artworkPools.get(load);
  if(!pool)return;
  pool.disposed=true;
  for(const job of pool.pending.values()){job.controller.abort();job.reject(new DOMException('Canceled','AbortError'));}
  pool.pending.clear();
  for(const entry of pool.cache.values())URL.revokeObjectURL(entry.url);
  pool.cache.clear();artworkPools.delete(load);
}
function cachedArtworkUrl(load:ArtworkLoaderFn,src:string){
  const pool=poolFor(load);
  const cached=pool.cache.get(src);
  if(cached){pool.cache.delete(src);pool.cache.set(src,cached);}
  return cached?.url;
}
function pumpArtwork(load:ArtworkLoaderFn,pool:ArtworkPool){
  if(pool.disposed)return;
  while(pool.active<4){
    const job=[...pool.pending.values()].find(j=>!j.started&&j.users>0);
    if(!job)return;
    job.started=true;pool.active++;
    void load(job.src,job.controller.signal).then(blob=>{
      if(pool.disposed||job.controller.signal.aborted)throw new DOMException('Canceled','AbortError');
      if(blob.size>8*1024*1024)throw Error('Artwork too large');
      const url=URL.createObjectURL(blob);
      pool.cache.set(job.src,{url,bytes:blob.size});pool.bytes+=blob.size;
      while(pool.cache.size>200||pool.bytes>32*1024*1024){
        const key=pool.cache.keys().next().value as string|undefined;
        if(key===undefined||key===job.src)break;
        const entry=pool.cache.get(key)!;pool.cache.delete(key);pool.bytes-=entry.bytes;URL.revokeObjectURL(entry.url);
      }
      job.resolve(url);
    }).catch(error=>{
      if(!job.controller.signal.aborted){
        pool.failed.set(job.src,Date.now()+30_000);
        while(pool.failed.size>200)pool.failed.delete(pool.failed.keys().next().value!);
      }
      job.reject(error);
    }).finally(()=>{
      if(pool.pending.get(job.src)===job)pool.pending.delete(job.src);
      pool.active--;pumpArtwork(load,pool);
    });
  }
}
function requestArtwork(load:ArtworkLoaderFn,src:string,signal:AbortSignal):Promise<string>{
  const pool=poolFor(load);
  const cached=cachedArtworkUrl(load,src);
  if(cached)return Promise.resolve(cached);
  if(signal.aborted)return Promise.reject(new DOMException('Canceled','AbortError'));
  if((pool.failed.get(src)??0)>Date.now())return Promise.reject(Error('Artwork unavailable'));
  let job=pool.pending.get(src);
  if(!job||job.controller.signal.aborted){
    if(pool.pending.size>=128)return Promise.reject(Error('Artwork queue full'));
    let resolve!:(url:string)=>void,reject!:(error:unknown)=>void;
    const promise=new Promise<string>((yes,no)=>{resolve=yes;reject=no;});
    job={src,controller:new AbortController(),users:0,started:false,promise,resolve,reject};
    pool.pending.set(src,job);
  }
  const entry=job;
  entry.users++;
  return new Promise<string>((resolve,reject)=>{
    let released=false;
    const release=()=>{
      if(released)return;released=true;signal.removeEventListener('abort',abort);
      entry.users--;
      if(entry.users===0&&pool.pending.get(src)===entry){
        entry.controller.abort();
        if(!entry.started){pool.pending.delete(src);entry.reject(new DOMException('Canceled','AbortError'));}
      }
    };
    const abort=()=>{release();reject(new DOMException('Canceled','AbortError'));};
    signal.addEventListener('abort',abort,{once:true});
    entry.promise.then(url=>{if(!signal.aborted)resolve(url);release();},error=>{reject(error);release();});
    pumpArtwork(load,pool);
  });
}

function ServerThumbnail({ src, load, onError }: {
  src: string; load: ArtworkLoaderFn; onError?: () => void;
}) {
  const marker=useRef<HTMLSpanElement>(null);
  const [image,setImage]=useState<{load:ArtworkLoaderFn;src:string;url:string}|undefined>();
  const url=image?.load===load&&image.src===src?image.url:undefined;
  useEffect(()=>{
    const cached=cachedArtworkUrl(load,src);
    if(cached){setImage({load,src,url:cached});return;}
    if(!marker.current)return;
    const request=new AbortController();
    const unobserve=observeThumbnail(marker.current,()=>{
      void requestArtwork(load,src,request.signal).then(url=>{
        if(!request.signal.aborted)setImage({load,src,url});
      }).catch(()=>{if(!request.signal.aborted)onError?.();});
    });
    return()=>{unobserve();request.abort();};
  },[src,load,onError]);
  return url?<ThumbnailImage src={url} onError={onError}/>:<span ref={marker} aria-hidden="true" className="thumbnail-observer"/>;
}

export function FavoriteIndicator({ active }: { active: boolean }) {
  return <span className={`favorite favorite-readonly ${active ? 'is-favorite' : ''}`} role="img" aria-label={active ? 'Favourite' : 'Not a favourite'}><Heart fill={active ? 'currentColor' : 'none'} /></span>;
}

export function Favorite({ title, active, portal, action, keyboard = false }: { title: string; active: boolean; portal?: boolean; action: () => void; keyboard?: boolean }) {
  const highlighted = active || portal;
  const label = `${active ? 'Remove' : 'Add'} ${title} ${active ? 'from' : 'to'} ${portal ? 'profile favourites (portal favourite)' : 'favourites'}`;
  return <IconButton data-tv-color="yellow" tabIndex={keyboard ? 0 : -1} className={`favorite ${highlighted ? 'is-favorite' : ''}`} label={label} aria-pressed={active} onClick={action}><Heart fill={highlighted ? 'currentColor' : 'none'} /></IconButton>;
}

export const HOLD_DURATION_MS = 400;

export type EpisodePreview = { label: string; date: string; synopsis: string };

export function runRemoteColor(event: KeyboardEvent, actions: Record<string, (() => void) | undefined>) {
  if (!isTv || event.defaultPrevented || event.repeat || event.altKey || event.ctrlKey || event.metaKey) return;
  const action = actions[event.key];
  if (action) { event.preventDefault(); action(); }
}

export function Card({ item, open, favorite, active, portalFavorite, progress, caption, watched, onHold, passiveFavorite, episodePreview, remoteFavorite, remoteInfo, remoteWatched }: {
  item: Media; open: () => void; favorite?: () => void; active?: boolean; portalFavorite?: boolean;
  progress?: number; caption?: string | null; watched?: boolean; onHold?: () => void; passiveFavorite?: boolean; episodePreview?: EpisodePreview;
  remoteFavorite?: () => void; remoteInfo?: () => void; remoteWatched?: () => void;
}) {
  const handlers = useHoldAction(open, onHold);
  return <article data-tv-color-scope onKeyDown={event => runRemoteColor(event, {
    ColorF1Green: remoteWatched, ColorF2Yellow: remoteFavorite, ColorF3Blue: remoteInfo,
  })} className={`card ${item.kind === 'YouTube' ? 'landscape' : ''} ${item.kind === 'Live TV' ? 'channel-card' : ''}`}>
    <button className="card-link" aria-label={item.title} data-focus-id={item.id}
      data-episode-label={episodePreview?.label} data-episode-date={episodePreview?.date} data-episode-synopsis={episodePreview?.synopsis}
      aria-description={episodePreview ? [episodePreview.label, episodePreview.date, episodePreview.synopsis].filter(Boolean).join('. ') : undefined} {...handlers}>
      {item.kind === 'Live TV' ? <div className="channel-art" aria-hidden="true"><Thumbnail src={item.artwork} fallback={item.fallbackArtwork} /><span>{item.meta}</span></div> : <Artwork item={item} progress={progress} watched={watched} badge />}
      {(remoteFavorite || remoteInfo || remoteWatched) && <span className="tv-card-remote-hints" aria-hidden="true">
        {remoteWatched && <span className="tv-remote-green" />}
        {remoteFavorite && <span className="tv-remote-yellow" />}
        {remoteInfo && <span className="tv-remote-blue" />}
      </span>}
      <strong>{item.title}</strong>
      {item.kind !== 'Live TV' && caption !== null && <small>{caption ?? item.meta}</small>}
    </button>
    {passiveFavorite ? <span className={`favorite favorite-indicator ${active || portalFavorite ? 'is-favorite' : ''}`} aria-hidden="true"><Heart fill={active || portalFavorite ? 'currentColor' : 'none'} /></span> : favorite && <Favorite title={item.title} active={!!active} portal={portalFavorite} action={favorite} />}
  </article>;
}

function previewAnchor(target: EventTarget | null): HTMLButtonElement | null {
  return target instanceof Element ? target.closest<HTMLButtonElement>('button[data-episode-label]') : null;
}

// Portal the bubble out of the scrolling rail so it is not clipped by overflow.
function EpisodePreviewBubble({ anchor }: { anchor: HTMLButtonElement }) {
  const bubble = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const position = () => {
      const element = bubble.current;
      if (!element) return;
      const rect = anchor.getBoundingClientRect();
      const rail = anchor.closest('.rail')?.getBoundingClientRect();
      if (!anchor.isConnected || rect.bottom <= 0 || rect.top >= window.innerHeight
        || rect.right <= 0 || rect.left >= window.innerWidth
        || (rail && (rect.right <= rail.left || rect.left >= rail.right))) {
        element.style.visibility = 'hidden';
        return;
      }
      const width = element.offsetWidth, height = element.offsetHeight;
      const left = Math.max(8, Math.min(rect.left + (rect.width - width) / 2, window.innerWidth - width - 8));
      element.style.left = left + 'px';
      element.style.top = Math.max(8, rect.top - height - 10) + 'px';
      element.style.visibility = 'visible';
    };
    position();
    window.addEventListener('scroll', position, true);
    window.addEventListener('resize', position);
    const observer = new ResizeObserver(position);
    observer.observe(anchor);
    if (bubble.current) observer.observe(bubble.current);
    return () => {
      window.removeEventListener('scroll', position, true);
      window.removeEventListener('resize', position);
      observer.disconnect();
    };
  }, [anchor]);
  return createPortal(<div ref={bubble} className="episode-preview-bubble" role="tooltip">
    {anchor.dataset.episodeLabel && <strong>{anchor.dataset.episodeLabel}</strong>}
    {anchor.dataset.episodeDate && <div className="episode-preview-date">{anchor.dataset.episodeDate}</div>}
    {anchor.dataset.episodeSynopsis && <p>{anchor.dataset.episodeSynopsis}</p>}
  </div>, document.body);
}

export function Shelf({ title, children, showEpisodePreview = false }: { title: string; children: ReactNode; showEpisodePreview?: boolean }) {
  const rail = useRef<HTMLDivElement>(null);
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const hovered = useRef<HTMLButtonElement | null>(null);
  useEffect(() => {
    if (!showEpisodePreview) { hovered.current = null; setAnchor(null); }
  }, [showEpisodePreview]);
  const focused = () => {
    const button = previewAnchor(document.activeElement);
    return button && rail.current?.contains(button) ? button : null;
  };
  function scroll(direction: number) {
    rail.current?.scrollBy({ left: direction * rail.current.clientWidth * .7, behavior: 'smooth' });
  }
  return <section className="shelf" aria-label={title}
    onFocusCapture={showEpisodePreview ? event => setAnchor(previewAnchor(event.target)) : undefined}
    onBlurCapture={showEpisodePreview ? event => {
      if (!event.currentTarget.contains(event.relatedTarget)) setAnchor(null);
      else setAnchor(previewAnchor(event.relatedTarget));
    } : undefined}
    onPointerOver={showEpisodePreview ? event => {
      if (event.pointerType === 'touch') return;
      const button = previewAnchor(event.target);
      if (button === hovered.current) return;
      hovered.current = button;
      setAnchor(button ?? focused());
    } : undefined}
    onPointerLeave={showEpisodePreview ? () => { hovered.current = null; setAnchor(focused()); } : undefined}>
    <div className="shelf-heading"><h2>{title}</h2><div>
      <IconButton tabIndex={-1} label={`Previous ${title}`} onClick={() => scroll(-1)}><ChevronLeft /></IconButton>
      <IconButton tabIndex={-1} label={`More ${title}`} onClick={() => scroll(1)}><ChevronRight /></IconButton>
    </div></div><div className="rail" ref={rail}>{children}</div>
    {showEpisodePreview && anchor?.isConnected && <EpisodePreviewBubble anchor={anchor} />}
  </section>;
}

/** Reserve a consistent artwork slot, even while loading or on image failure. */
export function RowArtwork({ src, fallback, kind }: { src?: string; fallback?: string; kind?: string }) {
  const Glyph = kind === 'live' ? Tv : kind === 'series' || kind === 'episode' ? Clapperboard : kind === 'video' || kind === 'channel' ? Play : Film;
  return <span className="row-artwork" aria-hidden="true">
    <Glyph className="row-artwork-placeholder" size={20} />
    <Thumbnail src={src} fallback={fallback} />
  </span>;
}

export function useHoldAction(open?: (event: MouseEvent<HTMLButtonElement>) => void, onHold?: () => void) {
  const timer = useRef<number | undefined>(undefined);
  const held = useRef(false);
  const clear = () => { window.clearTimeout(timer.current); timer.current = undefined; };
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const resetAfterRelease = () => {
    const cleanup = () => {
      window.removeEventListener('pointerup', reset, true);
      window.removeEventListener('keyup', reset, true);
    };
    const reset = () => {
      cleanup();
      window.setTimeout(() => { held.current = false; }, 0);
    };
    window.addEventListener('pointerup', reset, { once: true, capture: true });
    window.addEventListener('keyup', reset, { once: true, capture: true });
  };
  const triggerHold = (fromRightClick = false) => {
    if (!onHold || held.current) return;
    clear();
    held.current = true;
    if (fromRightClick) window.setTimeout(() => { held.current = false; }, 0);
    else resetAfterRelease();
    onHold();
  };
  const startHold = () => {
    if (!onHold) return;
    held.current = false;
    clear();
    timer.current = window.setTimeout(() => {
      timer.current = undefined;
      triggerHold();
    }, HOLD_DURATION_MS);
  };
  const holdHandlers = onHold ? {
    onKeyDown: (event: React.KeyboardEvent<HTMLButtonElement>) => {
      if (event.key !== 'Enter') return;
      event.preventDefault();
      if (!event.repeat) startHold();
    },
    onKeyUp: (event: React.KeyboardEvent<HTMLButtonElement>) => {
      if (event.key !== 'Enter' || timer.current === undefined) return;
      event.preventDefault();
      clear();
      event.currentTarget.click();
    },
    onPointerDown: (event: React.PointerEvent<HTMLButtonElement>) => {
      if (event.button === 0 || event.pointerType === 'touch') startHold();
    },
    onPointerUp: clear,
    onPointerLeave: clear,
    onPointerCancel: clear,
    onBlur: clear,
    onContextMenu: (event: React.MouseEvent) => {
      event.preventDefault();
      if (event.button === 2 || (event.button === 0 && event.detail === 0)) triggerHold(event.button === 2);
    },
  } : {};
  const activate = (event: MouseEvent<HTMLButtonElement>) => {
    if (held.current) { event.preventDefault(); held.current = false; return; }
    open?.(event);
  };
  return { ...holdHandlers, onClick: activate };
}

export function Row({ title, detail, open, trailing, leading, onFocus, onHold, selectOnFocus, selected, focusId, remoteInfo, remoteFavorite, remoteWatched }: { remoteInfo?: () => void; remoteFavorite?: () => void; remoteWatched?: () => void; selectOnFocus?: boolean; selected?: boolean; focusId?: string; title: string; detail?: string; open?: (event: MouseEvent<HTMLButtonElement>) => void; trailing?: ReactNode; leading?: ReactNode; onFocus?: () => void; onHold?: () => void }) {
  const handlers = useHoldAction(open, onHold);
  const content = <>{leading && <span className="row-leading">{leading}</span>}<span><strong>{title}</strong>{detail && <small>{detail}</small>}</span></>;
  return <div className="row" data-tv-color-scope onKeyDown={event => runRemoteColor(event, {
    ColorF1Green: remoteWatched, ColorF2Yellow: remoteFavorite, ColorF3Blue: remoteInfo,
  })}>{open ? <button className="row-main" data-navigation={selectOnFocus ? 'select-on-focus' : undefined} aria-pressed={selectOnFocus ? selected : undefined} data-focus-id={focusId} {...handlers} onFocus={onFocus}>{content}</button> : <div className="row-main">{content}</div>}{trailing}</div>;
}

export function Dialog({ title, children, close, className = '', initialFocus, headerActions }: {
  title: string; children: ReactNode; close: () => void; className?: string; initialFocus?: RefObject<HTMLElement | null>; headerActions?: ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const element = dialog.current!;
    const opener = document.activeElement;
    element.showModal();
    initialFocus?.current?.focus({ preventScroll: true });
    return () => {
      element.close();
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus({ preventScroll: true });
    };
  }, [initialFocus]);
  return <dialog ref={dialog} data-tv-color-scope className={className} aria-label={title} onCancel={event => { if (event.target !== dialog.current) return; event.preventDefault(); close(); }} onClick={event => { if (event.target === dialog.current) close(); }}>
    <div className="dialog-inner"><header><h2>{title}</h2><div className="dialog-header-actions">{headerActions}<IconButton label="Close" onClick={close}><X /></IconButton></div></header>{children}</div>
  </dialog>;
}

export type DialogAction = { label: string; run: () => void; disabled?: boolean; primary?: boolean; remoteColor?: "red" | "green" | "yellow" | "blue" };

/** Common media action menu. Each action occupies its own row for consistent
 * remote/keyboard traversal, regardless of title length or action count. */
export function ActionDialog({ title, subtitle, actions, close, error, busy, note }: {
  title: string; subtitle: string; actions: DialogAction[]; close: () => void;
  error?: string; busy?: boolean; note?: string;
}) {
  const initialFocus = useRef<HTMLButtonElement>(null);
  const preferred = actions.findIndex(action => action.primary && !action.disabled);
  const first = preferred >= 0 ? preferred : actions.findIndex(action => !action.disabled);
  return <Dialog className="media-action-dialog" title={title} close={() => { if (!busy) close(); }} initialFocus={initialFocus}>
    <p className="media-action-subtitle">{subtitle}</p>
    {note && <p className="media-action-note">{note}</p>}
    {error && <p className="media-action-error" role="alert">{error}</p>}
    <footer>{actions.map((action, i) => <Button key={i} ref={i === first ? initialFocus : undefined}
      data-tv-color={action.remoteColor} primary={action.primary} disabled={busy || action.disabled} onClick={action.run}>{action.label}</Button>)}</footer>
  </Dialog>;
}

export const browsePageSize = 40;

export function BrowseLoadMarker({ shown, total, loadMore, batchSize, busy = false }: {
  shown: number; total?: number; loadMore: () => void; batchSize?: number; busy?: boolean;
}) {
  const marker = useRef<HTMLDivElement>(null);
  const callback = useRef(loadMore);
  callback.current = loadMore;
  const triggered = useRef<number | undefined>(undefined);
  useEffect(() => {
    const element = marker.current;
    if (!element || busy || triggered.current === shown) return;
    const pane = element.closest('[data-browse-pane]') ?? element.parentElement;
    const cards = pane?.querySelectorAll('.poster-grid .card-link, .row-main, .channel-row > button:first-child');
    // Halfway through the newest batch; end marker covers filtered lists.
    const midpoint = batchSize && cards?.length
      ? cards[Math.max(0, cards.length - Math.ceil(batchSize / 2) - 1)] : undefined;
    function trigger() {
      if (triggered.current === shown) return;
      triggered.current = shown;
      observer.disconnect();
      callback.current();
    }
    const observer = new IntersectionObserver(entries => {
      if (entries.some(entry => entry.isIntersecting)) trigger();
    }, { rootMargin: batchSize ? '0px' : '120px' });
    observer.observe(element);
    if (midpoint) observer.observe(midpoint);
    // A scrollbar drag or rapid scroll can skip the midpoint's intersection.
    function checkPassedMidpoint() {
      if (!midpoint || !pane || !midpoint.isConnected) return;
      const bounds = pane.getBoundingClientRect();
      const bottom = Math.min(window.innerHeight, bounds.bottom);
      if (bottom > Math.max(0, bounds.top) && midpoint.getBoundingClientRect().top < bottom) trigger();
    }
    window.addEventListener('scroll', checkPassedMidpoint, true);
    checkPassedMidpoint();
    return () => {
      observer.disconnect();
      window.removeEventListener('scroll', checkPassedMidpoint, true);
    };
  }, [shown, total, batchSize, busy]);
  return total === undefined || shown < total ? <div ref={marker} className="browse-load-marker" aria-hidden="true" /> : null;
}

export function Empty({ children = 'No matches found' }: { children?: ReactNode }) {
  return <p className="empty muted">{children}</p>;
}
