import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type ButtonHTMLAttributes, type CSSProperties, type MouseEvent, type ReactNode, type Ref, type RefObject } from 'react';
import { ChevronLeft, ChevronRight, Heart, Play, Search, X } from 'lucide-react';
import { clock, type Media } from './catalog';
import logoUrl from './logo.png';

const mobileMediaQuery = '(max-width: 650px)';

export function isTvLayout() {
  return document.documentElement.classList.contains('tv');
}

function subscribeMobile(listener: () => void) {
  if (typeof window === 'undefined' || !window.matchMedia) return () => {};
  const media = window.matchMedia(mobileMediaQuery);
  media.addEventListener('change', listener);
  return () => media.removeEventListener('change', listener);
}

function getMobileSnapshot() {
  if (isTvLayout()) return false;
  return typeof window !== 'undefined' && !!window.matchMedia?.(mobileMediaQuery).matches;
}

/** Reports whether the mockup viewport is in compact mobile mode. */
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
    <strong>Media Hub</strong>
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
export function Tabs({ options, value, change, label = 'Filter view', forceDropdownOnMobile = false }: {
  options: (string | [string, string])[]; value: string; change: (value: string) => void; label?: string; forceDropdownOnMobile?: boolean;
}) {
  const isMobile = useIsMobile();
  const hostRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const [fitsRow, setFitsRow] = useState(true);
  const normalized = options.map(option => (typeof option === 'string' ? [option, option] : option) as [string, string]);
  const signature = normalized.map(([key, text]) => `${key}:${text}`).join('|');

  useLayoutEffect(() => {
    if (!isMobile || forceDropdownOnMobile) {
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
  }, [isMobile, forceDropdownOnMobile, signature]);

  if (!isMobile) {
    return <div className="tabs">{normalized.map(([key, text]) =>
      <Button selectOnFocus key={key} primary={value === key} aria-pressed={value === key} onClick={() => { if (value !== key) change(key); }}>{text}</Button>
    )}</div>;
  }

  return <div ref={hostRef} className={`tabs-responsive ${!forceDropdownOnMobile && fitsRow ? 'fits-row' : 'uses-dropdown'}`}>
    {!forceDropdownOnMobile && <div className="measure-clip" aria-hidden="true">
      <div ref={measureRef} className="tabs tabs-single-row tabs-measure">
        {normalized.map(([key, text]) => <span key={key} className="button">{text}</span>)}
      </div>
    </div>}
    {!forceDropdownOnMobile && fitsRow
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
    {badge && item.kind === 'YouTube' && <><span className="brand-badge"><Play size={12} fill="currentColor" /> YouTube</span><span className="duration">{clock(item.seconds ?? 0)}</span></>}
    {watched && <span className="watched-badge">Watched</span>}
    {progress !== undefined && <Meter value={progress} />}
  </div>;
}

export function FavoriteIndicator({ active }: { active: boolean }) {
  return <span className={`favorite favorite-readonly ${active ? 'is-favorite' : ''}`} role="img" aria-label={active ? 'Favorite' : 'Not a favorite'}><Heart fill={active ? 'currentColor' : 'none'} /></span>;
}

export function Favorite({ title, active, action }: { title: string; active: boolean; action: () => void }) {
  return <IconButton tabIndex={-1} onMouseDown={event => event.preventDefault()} className={`favorite ${active ? 'is-favorite' : ''}`} label={`${active ? 'Remove' : 'Add'} ${title} ${active ? 'from' : 'to'} favorites`} aria-pressed={active} onClick={action}><Heart fill={active ? 'currentColor' : 'none'} /></IconButton>;
}

export function Card({ item, open, favorite, active, progress, caption, watched, onHold, passiveFavorite }: {
  item: Media; open: () => void; favorite?: () => void; active?: boolean; portalFavorite?: boolean;
  progress?: number; caption?: string | null; watched?: boolean; onHold?: () => void; passiveFavorite?: boolean;
}) {
  const holdTimer = useRef<number | undefined>(undefined);
  const held = useRef(false);
  const cancelHold = () => {
    window.clearTimeout(holdTimer.current);
    holdTimer.current = undefined;
  };
  useEffect(() => () => window.clearTimeout(holdTimer.current), []);
  const startHold = () => {
    if (!onHold) return;
    cancelHold();
    held.current = false;
    holdTimer.current = window.setTimeout(() => {
      holdTimer.current = undefined;
      held.current = true;
      onHold();
    }, 550);
  };
  return <article className={`card ${item.kind === 'YouTube' ? 'landscape' : ''} ${item.kind === 'Live TV' ? 'channel-card' : ''}`}>
    <button className="card-link" data-focus-id={item.id} onClick={() => {
      if (!held.current) open();
      held.current = false;
    }}
      onKeyDown={onHold && (event => {
        if (event.key !== 'Enter') return;
        event.preventDefault();
        if (!event.repeat) startHold();
      })}
      onKeyUp={onHold && (event => {
        if (event.key !== 'Enter' || holdTimer.current === undefined) return;
        event.preventDefault();
        cancelHold();
        open();
      })}
      onPointerDown={onHold && (event => { if (event.button === 0) startHold(); })}
      onPointerUp={onHold && cancelHold} onPointerLeave={onHold && cancelHold}
      onPointerCancel={onHold && cancelHold} onBlur={onHold && cancelHold}
      onContextMenu={onHold && (event => {
        event.preventDefault();
        if (event.button === 2 || (event.button === 0 && event.detail === 0)) onHold();
      })}>
      {item.kind === 'Live TV' ? <div className="channel-art">{item.meta}</div> : <Artwork item={item} progress={progress} watched={watched} badge />}
      <strong>{item.title}</strong>
      {item.kind !== 'Live TV' && caption !== null && <small>{caption ?? item.meta}</small>}
    </button>
    {passiveFavorite ? <span className={`favorite favorite-indicator ${active ? 'is-favorite' : ''}`} aria-hidden="true"><Heart fill={active ? 'currentColor' : 'none'} /></span> : favorite && <Favorite title={item.title} active={!!active} action={favorite} />}
  </article>;
}

export function Shelf({ title, children }: { title: string; children: ReactNode }) {
  const rail = useRef<HTMLDivElement>(null);
  function scroll(direction: number) {
    rail.current?.scrollBy({ left: direction * rail.current.clientWidth * .7, behavior: 'smooth' });
  }
  return <section className="shelf" aria-label={title}><div className="shelf-heading"><h2>{title}</h2><div>
    <IconButton tabIndex={-1} onMouseDown={event => event.preventDefault()} label={`Previous ${title}`} onClick={() => scroll(-1)}><ChevronLeft /></IconButton>
    <IconButton tabIndex={-1} onMouseDown={event => event.preventDefault()} label={`More ${title}`} onClick={() => scroll(1)}><ChevronRight /></IconButton>
  </div></div><div className="rail" ref={rail}>{children}</div></section>;
}

export function useHoldAction(open?: (event: MouseEvent<HTMLButtonElement>) => void, onHold?: () => void) {
  const timer = useRef<number | undefined>(undefined);
  const held = useRef(false);
  const clear = () => { window.clearTimeout(timer.current); timer.current = undefined; };
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const startHold = () => {
    if (!onHold) return;
    held.current = false;
    clear();
    timer.current = window.setTimeout(() => {
      timer.current = undefined;
      held.current = true;
      onHold();
    }, 550);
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
    onPointerDown: (event: React.PointerEvent<HTMLButtonElement>) => { if (event.button === 0) startHold(); },
    onPointerUp: clear,
    onPointerLeave: clear,
    onPointerCancel: clear,
    onBlur: clear,
    onContextMenu: (event: React.MouseEvent) => { event.preventDefault(); held.current = true; clear(); onHold(); },
  } : {};
  const activate = (event: MouseEvent<HTMLButtonElement>) => {
    if (held.current) { event.preventDefault(); held.current = false; return; }
    open?.(event);
  };
  return { ...holdHandlers, onClick: activate };
}

export function Row({ title, detail, open, onHold, trailing, leading, selectOnFocus, selected }: { selectOnFocus?: boolean; selected?: boolean; title: string; detail?: string; open?: (event: MouseEvent<HTMLButtonElement>) => void; onHold?: () => void; trailing?: ReactNode; leading?: ReactNode }) {
  const handlers = useHoldAction(open, onHold);
  const content = <>{leading && <span className="row-leading">{leading}</span>}<span><strong>{title}</strong>{detail && <small>{detail}</small>}</span></>;
  return <div className="row">{open ? <button className="row-main" data-navigation={selectOnFocus ? 'select-on-focus' : undefined} aria-pressed={selectOnFocus ? selected : undefined} {...handlers}>{content}</button> : <div className="row-main">{content}</div>}{trailing}</div>;
}

export function Dialog({ title, children, close, className = '', initialFocus }: { title: string; children: ReactNode; close: () => void; className?: string; initialFocus?: RefObject<HTMLElement | null> }) {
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
  return <dialog ref={dialog} className={className} aria-label={title} onCancel={event => { event.preventDefault(); close(); }} onClick={event => { if (event.target === dialog.current) close(); }}>
    <div className="dialog-inner"><header><h2>{title}</h2><IconButton label="Close" onClick={close}><X /></IconButton></header>{children}</div>
  </dialog>;
}

export type DialogAction = { label: string; run: () => void; disabled?: boolean; primary?: boolean };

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
    <footer>{actions.map((action, index) => <Button key={index} ref={index === first ? initialFocus : undefined}
      primary={action.primary} disabled={busy || action.disabled} onClick={action.run}>{action.label}</Button>)}</footer>
  </Dialog>;
}

export const browsePageSize = 8;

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
    }, { rootMargin: '0px' });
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
