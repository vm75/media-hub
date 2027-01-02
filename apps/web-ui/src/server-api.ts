import { traceUi } from './diagnostics';
// A2 HTTP contract. Keep provider credentials and raw provider responses on the server.
export type BaseSort = 'name' | 'name_desc' | 'updated' | 'updated_asc' | 'channel_number' | 'channel_number_desc';
export type BrowseSort = BaseSort | 'recent';
export type BrowseOrder = BaseSort | `recent_${BaseSort}`;
export type ServerKind = 'live' | 'movie' | 'series';
export type ServerItem = {
  id: string; kind: ServerKind | 'episode'; parent: string | null; title: string;
  added: number | string | null; favorite: boolean; watched: boolean; position: number;
  artwork?: string | null;
  logo_available?: boolean;
  channel_number?: number | null;
  portal_favorite?: boolean;
  watch_next_hidden?: boolean;
  watch_next_tracked?: boolean;
  catchup?: boolean;
  progress?: number | null;
  year?: string | null;
  seasons?: number | null;
  updated?: number | null;
  source?: 'portal' | 'local';
  available?: boolean;
  versions?: { id: string; label: string; mime?: string }[];
};
export type ServerCategory = { id: string; name: string; hidden: boolean };
export type CatalogJobStatus = {state:'idle'|'queued'|'running'|'completed'|'failed'|'canceled'; available?:number; complete?:boolean; count?:number; error?:string; code?:string; retryable?:boolean; retry_after?:number|null; last_success?:number|null; observed_rows?:number|null; reported_rows?:number|null; last_progress?:number|null};

export type LocalEpisode = {id:string;title:string;season:string;number:string;versions:ServerItem['versions'];position?:number;watched?:boolean;plot?:string|null;runtime?:string|number|null;episode_start?:number|null;episode_end?:number|null;is_special?:boolean};
export type LocalTitle = Omit<ServerItem,'seasons'> & {plot?:string|null;runtime?:string|number|null;genres?:string[];seasons?:{id:string;number?:string;title:string;is_special?:boolean;episodes:LocalEpisode[]}[]};
export type LocalLibraryRoot = {hidden?:boolean;revision?:number;location?:string;id:string;label:string;kind:'movie'|'series';available:boolean;count:number;last_success:number|null;state:string;examined:number;skipped:number;code:string|null;job?:string};
export type CatalogTitle = { id: string; title: string; channel_number?: number | null };
export type CatalogIndex = { bounded: boolean; complete: boolean; revision?: string; available?: number; offset?: number; next_offset?: number | null; items: CatalogTitle[] };
export type CatchupOptions = { q?: string; sort?: BrowseOrder; pin_favorites?: boolean };
export type CatalogWindow = {items:ServerItem[];total:number;revision:string;limit:number;offset?:number;anchor?:number|null};
export type CatalogCounts = { all: number; favorites: number; categories: Record<string, number> };
export type Portal = {
  id: string;
  label: string;
  url?: string;
  active?: boolean;
  catalog_generation?: string;
  connected?: boolean | null;
  busy?: boolean;
  can_manage?: boolean;
  allow_http_media?: boolean;
  allow_multiple_streams?: boolean;
};
export type PortalDetails = {
  id: string;
  label: string;
  url: string;
  mac: string;
  mag520: boolean;
  timezone?: string | null;
  user_agent?: string | null;
  hw_version?: string | null;
  image_version?: string | null;
  portal_version?: string | null;
  media_user_agent?: string | null;
  allow_http_media?: boolean;
  allow_multiple_streams?: boolean;
  configured: {
    serial: boolean;
    device_id: boolean;
    device_id2: boolean;
    signature: boolean;
    prehash: boolean;
    hw_version_2: boolean;
    adid: boolean;
  };
};
export type PortalInput = {
  label: string;
  url: string;
  mac: string;
  mag520: boolean;
  serial?: string;
  device_id?: string;
  device_id2?: string;
  signature?: string;
  prehash?: string;
  hw_version_2?: string;
  adid?: string;
  timezone?: string;
  user_agent?: string;
  hw_version?: string;
  image_version?: string;
  portal_version?: string;
  media_user_agent?: string;
  allow_http_media?: boolean;
  allow_multiple_streams?: boolean;
};
export type ServerProfile = { id: number; name: string; account: string; client: string; default?: boolean };
export type Connection = { connected: boolean | null; busy?: boolean };
export type Guide = { fetched: number; refresh_failed: boolean; refresh_message?: string; programs: { start: number; end: number; title: string; description: string }[] };
export type SeriesRefresh = { state: 'idle' | 'queued' | 'running' | 'completed' | 'failed' | 'canceled'; error?: string; code?: string };
export type Series = { complete: boolean; caught_up: boolean; refresh_failed?: boolean; browse?: boolean;
  seasons?: {id: string; rank?: number; refresh: SeriesRefresh}[]; seasons_refresh?: SeriesRefresh; full_refresh?: SeriesRefresh; episodes: { season: string; id: string; watch_id: string; title: string; season_order?: number; episode_order?: number; watched: boolean; position: number; favorite: boolean }[] };
export type Selection = {source?:'local'|'portal';version?:string} & ({ kind: 'live' | 'movie' | 'saved'; id: string } | { kind: 'series'; id: string; season: string; episode: string } | { kind: 'catchup'; id: string; date: string; program: string });
export type ArchiveProgram = { id: string; title: string; start: number; end: number };
export type ArchiveGuide = { items: ArchiveProgram[]; stale?: boolean };
export type Transfer = { id: number; title: string; kind: 'live' | 'movie' | 'episode' | 'catchup'; archive?: { channel: string; channel_title: string; start: number }; state: 'queued' | 'running' | 'stopping' | 'complete' | 'failed' | 'canceled'; bytes: number; error?: string | null };
export type TransferSelection = { kind: ServerKind; id: string; season?: string; episode?: string } | Extract<Selection, { kind: 'catchup' }>;
export type Lease = { id: number; url: string; user_agent?: string; resume: number; lease_seconds: number; hls?: boolean; allow_http_media?: boolean; duration_ms?: number; remux_seek?: boolean };
export type Checkpoint = { position: number; duration: number; played: number; finished: boolean };
export type CatalogScope = { kind: ServerKind | 'local-library'; category?: string | null };
export type ServerEvent = { topic: string; catalog_scope?: CatalogScope; item?: Pick<ServerItem, 'kind' | 'id'>; account?: string; profile?: number; revision?: number };
export type HistoryRow = { season_number?: string|null; item: ServerItem; episode: [string, string, string, string | null] | null; last_played: number; catalog_id?: string | null; episode_title?: string | null };
export type YouTubeStatus = { configured: boolean; connected: boolean; can_manage: boolean; pending: boolean; reauthorization_required?: boolean };
export type YouTubeChannel = { played_at?: number | null; id: string; title: string; artwork?: string | null; favorite?: boolean; watch_next_tracked?: boolean; video_count?: number | null };
export type YouTubePlaylist = Pick<YouTubeChannel, 'id' | 'title' | 'artwork' | 'favorite' | 'video_count'> & { linked?: boolean };
export type YouTubeVideo = { entry_id?: string; position?: number; played_at?: number | null; channel_played_at?: number | null; channel_favorite?: boolean; id: string; title: string; channel: string; channel_id?: string | null; published: string; artwork?: string | null; watched?: boolean; automatic_next?: boolean };
export type YouTubeLibraryItem = ({kind: 'video'; watched_at?: number | null} & YouTubeVideo) | ({kind: 'channel'; updated?: number | null; published?: string | null} & YouTubeChannel);
export type YouTubePage<T> = { items: T[]; next?: string | null; partial?: boolean; total?: number | null };
export type Method = 'GET' | 'POST' | 'PUT' | 'DELETE';
export type ParentalStatus = { configured: boolean; unlocked: boolean; can_reset: boolean };
export interface Transport {
  getAdultSession?: () => string | undefined;
  setAdultSession?: (value?: string) => void;
  artwork?: (path: string, signal: AbortSignal) => Promise<Blob>;
  request(method: Method, path: string, body?: object, idempotencyKey?: string, signal?: AbortSignal): Promise<{ status: number; data: unknown }>;
}

export class ServerError extends Error {
  constructor(readonly status: number, readonly code: string, readonly retryable: boolean, message?: string) {
    super(code==='library_conflict'&&message?message:code === 'profile_unavailable' ? 'Profile name unavailable or profile limit reached' : code === 'invalid_client_token' && message ? message : code === 'invalid_portal' && message ? message : code === 'duplicate_portal' ? 'A portal with this URL and MAC address already exists.' : code === 'portal_limit' ? 'Portal limit reached.' : code === 'browser_media_origin' ? 'This provider media address requires explicit approval in the server configuration' : code === 'browser_media_format' ? 'The provider returned an unsupported media format' : code === 'playback_active' ? message || 'This portal account already has an active stream.' : status === 401 ? 'Invalid server grant' : status === 403 ? 'Not authorized for this account' :
      code === 'playlist_unavailable' && message ? message :
      code === 'portal_rate_limited' ? 'The IPTV portal is rate limiting requests. Retry after the cooldown.' :
      code === 'catalog_revision_changed' ? 'The catalog changed. Reload the current window.' :
      code === 'portal_busy' ? 'The IPTV portal is handling another request. Retry shortly.' :
      code === 'portal_timeout' ? 'The IPTV portal did not respond in time. Retry when ready.' :
      code === 'portal_unreachable' ? 'Media Hub could not reach the IPTV portal. Check the provider connection.' :
      code === 'portal_authentication' ? 'The IPTV portal rejected its credentials. Check Portal Management settings.' :
      code === 'portal_invalid_response' ? 'The IPTV portal returned an invalid response. Retry shortly.' :
      code === 'portal_http_error' ? (message && /^The IPTV portal returned HTTP [1-5][0-9]{2}\.$/.test(message) ? message : 'The IPTV portal returned an HTTP error.') :
      code === 'portal_error' ? 'The upstream service could not complete this request. Retry shortly.' :
      code === 'storage_error' ? 'Media Hub could not read or update its library. Retry; check server logs if this persists.' :
      status === 429 ? 'Portal is busy; try again' : status === 404 ? 'Item or session no longer available' :
      status === 504 ? 'The upstream service timed out. Retry shortly.' :
      status === 502 || status === 503 ? 'The upstream service is unavailable. Retry shortly.' :
      status === 400 ? 'The server rejected this request.' :
      status === 409 ? 'This operation conflicts with the current server state.' :
      'Media Hub request failed (HTTP ' + status + ').');
  }
}

const endpoint = (path: string, query?: Record<string, string | number | boolean>) =>
  '/api/v1/' + path + (query ? '?' + new URLSearchParams(Object.entries(query).map(([k, v]) => [k, String(v)])).toString() : '');

const favoritesPath = (kind?: ServerKind, offset = 0, force = false, sort: BrowseOrder = 'name', limit = kind ? 100 : 200) =>
  endpoint('favorites', { sort, sync: true, offset, limit, ...(kind ? { kind } : {}), ...(force ? { force: true } : {}) });
const catalogPath = (kind: ServerKind, offset = 0, category?: string, q = '', limit = 100, sort: BrowseOrder = 'name', pinFavorites = true) =>
  endpoint('catalog', { kind, offset, q, limit, sort, pin_favorites: pinFavorites, ...(category === undefined ? {} : { category }) });
export const itemKey = (kind: ServerItem['kind'], id: string,source?:string) => (source==='local'?'local:':'') + kind + ':' + encodeURIComponent(id);

const cacheable = new Set(['capabilities', 'categories', 'counts', 'catalog', 'catalog/index', 'search', 'details', 'epg', 'series', 'favorites', 'history', 'watch', 'catchup', 'catchup/channels', 'youtube/queue']);
const endpointName = (path: string) => {
  const name = path.split('?')[0];
  for (const scoped of ['catchup/channels', 'youtube/queue', 'catalog/index']) if (name.endsWith('/' + scoped)) return scoped;
  return name.split('/').pop() ?? '';
};

type CachedRead = { forced?: boolean; expires: number; promise: Promise<unknown>; controller?: AbortController; users?: number };

export class ServerApi {
  private hits = 0;
  private misses = 0;
  // In-memory, bounded and scoped to this authenticated grant. Never cache leases.
  private readonly reads = new Map<string, CachedRead>();

  invalidate(topic = 'resync', item?: ServerEvent['item'], scope?: CatalogScope) {
    if (topic === 'transfers' || topic === 'profiles' || topic === 'epg' || topic === 'offline' || topic === 'unauthorized') return;
    if(scope?.kind==='local-library'){scope=undefined;this.reads.delete(endpoint('capabilities'));}
    const affected = topic === 'youtube' ? ['youtube/queue']
      : topic === 'archive-guide' ? ['catchup']
      : topic === 'favorites' ? ['counts', 'favorites', 'catalog', 'catalog/index', 'search', 'watch', 'history', 'catchup/channels', 'series']
      : topic === 'watch' ? ['history', 'watch', 'series', 'catalog', 'catalog/index', 'search', 'favorites', 'catchup/channels']
      : topic === 'series' ? ['series', 'history', 'catalog', 'watch', 'search']
      : topic === 'catchup' ? ['catalog', 'catalog/index', 'search', 'favorites', 'history', 'watch', 'catchup/channels']
      : topic === 'catalog' ? ['categories', 'counts', 'catalog', 'catalog/index', 'search', 'favorites', 'history', 'watch', 'series', 'catchup/channels']
      : topic === 'portals' ? [...cacheable]
      : [...cacheable];
    for (const path of [...this.reads.keys()]) {
      const name = endpointName(path);
      if (!affected.includes(name)) continue;
      if (topic === 'catalog' && scope) {
        const q = new URLSearchParams(path.split('?')[1]);
        if (q.has('kind') && q.get('kind') !== scope.kind) continue;
        if ((name === 'catalog' || name === 'catalog/index') && scope.category && q.has('category') && q.get('category') !== scope.category) continue;
        if (scope.category && name === 'categories') continue;
        if (name === 'catchup/channels' && scope.kind !== 'live') continue;
      }
      if ((name === 'catalog/index' || name === 'catchup/channels') && topic === 'watch' && !path.includes('sort=recent_')) continue;
      if (name === 'catalog/index' && topic === 'favorites' && path.includes('pin_favorites=false')) continue;
      if (item && (topic === 'watch' || topic === 'favorites' || topic === 'series')) {
        const query = new URLSearchParams(path.split('?')[1]);
        const kind = name === 'series' ? 'series' : query.get('kind');
        if (kind && kind !== item.kind) continue;
        if ((name === 'watch' || name === 'series') && query.get('id') !== item.id) continue;
        if (name === 'catchup/channels' && item.kind !== 'live') continue;
      }
      if ((topic === 'series' || (topic === 'watch' && !path.includes('sort=recent_'))) && name === 'catalog' && path.includes('kind=live')) continue;
      if (topic === 'series' && name === 'catalog' && path.includes('kind=movie')) continue;
      if (topic === 'catchup' && name === 'catalog' && !path.includes('kind=live')) continue;
      this.reads.get(path)?.controller?.abort();
      this.reads.delete(path);
    }
  }

  constructor(private readonly transport: Transport) {}

  private call<T>(method: Method, path: string, body?: object, key?: string, signal?: AbortSignal): Promise<T> {
    const name = endpointName(path);
    if (path.includes('source=local') || path.includes('source=all') || method !== 'GET' || !cacheable.has(name) || (path.includes('force=true'))) {
      return this.request<T>(method, path, body, key, signal);
    }
    return this.read<T>(path, signal);
  }

  private read<T>(path: string, signal?: AbortSignal, refreshPath?: string): Promise<T> {
    const name = endpointName(path);
    const existing = this.reads.get(path);
    if (existing && !existing.controller?.signal.aborted && existing.expires > Date.now() && (!refreshPath || existing.forced)) {
      if (traceUi) console.debug('media-hub cache hit', name, ++this.hits, this.misses);
      this.reads.delete(path);this.reads.set(path,existing);
      return this.observe<T>(path, existing, signal);
    }
    if (traceUi) console.debug('media-hub cache miss', name, this.hits, ++this.misses);
    const entry: CachedRead = { forced: !!refreshPath, expires: Infinity, promise: Promise.resolve(), controller: signal ? new AbortController() : undefined };
    entry.promise = this.request<T>('GET', refreshPath ?? path, undefined, undefined, entry.controller?.signal).then(value => {
      entry.forced = false;
      entry.controller = undefined;
      const failedGuide = name === 'epg' && (value as Guide).refresh_failed;
      entry.expires = Date.now() + (failedGuide ? 5_000 : name === 'details' || name === 'catalog/index' ? 300_000 : 60_000);
      return value;
    }, error => {
      if (this.reads.get(path) === entry) {
        if (refreshPath && existing && Number.isFinite(existing.expires)) this.reads.set(path, existing);
        else this.reads.delete(path);
      }
      throw error;
    });
    this.reads.delete(path);
    this.reads.set(path, entry);
    // A title index is much larger than a card page. Limit it independently.
    if (name === 'catalog/index') {
      const indexes = [...this.reads.keys()].filter(key => endpointName(key) === 'catalog/index');
      while (indexes.length > 6) this.reads.delete(indexes.shift()!);
    }
    if (this.reads.size > 512) this.reads.delete(this.reads.keys().next().value!);
    return this.observe<T>(path, entry, signal);
  }

  private observe<T>(path: string, entry: CachedRead, signal?: AbortSignal): Promise<T> {
    const promise = entry.promise as Promise<T>;
    if (!entry.controller) return promise;
    entry.users = (entry.users ?? 0) + 1;
    if (!signal) return promise;
    const release = () => {
      if (--entry.users! || !entry.controller) return;
      if (this.reads.get(path) === entry) this.reads.delete(path);
      entry.controller.abort();
    };
    if (signal.aborted) release();
    else signal.addEventListener('abort', release, { once: true });
    return promise.finally(() => signal.removeEventListener('abort', release));
  }

  private async request<T>(method: Method, path: string, body?: object, key?: string, signal?: AbortSignal): Promise<T> {
    const { status, data } = await this.transport.request(method, path, body, key, signal);
    if (status < 200 || status >= 300) {
      const envelope = data as { error?: { code?: string; message?: string; retryable?: boolean } } | null;
      throw new ServerError(status, envelope?.error?.code ?? 'request_failed', envelope?.error?.retryable ?? false, envelope?.error?.message);
    }
    return data as T;
  }

  youtubeStatus() { return this.call<YouTubeStatus>('GET', endpoint('youtube/status')); }
  youtubeConnect() { return this.call<{ url: string; user_code: string; expires_seconds: number }>('POST', endpoint('youtube/connect'), {}); }
  youtubeDisconnect() { return this.call<{ connected: false; revoked: boolean }>('DELETE', endpoint('youtube/connect')); }
  youtubePlaylists(page?: string, force = false) {
    return this.call<YouTubePage<YouTubePlaylist>>('GET', endpoint('youtube/playlists', { ...(page && { page }), force }));
  }
  setYouTubePlaylistLink(id: string, add: boolean) {
    return this.call<{ updated: boolean }>('PUT', endpoint('youtube/playlist-link'), { id, add });
  }
  youtubePlaylistItems(playlist: string, page?: string, force = false) {
    return this.call<YouTubePage<YouTubeVideo>>('GET', endpoint('youtube/playlist-items', { playlist, ...(page && { page }), force }));
  }
  setYouTubePlaylistFavorite(id: string, value: boolean) {
    return this.call<{ updated: boolean }>('PUT', endpoint('youtube/playlist-favorite'), { id, value });
  }
  youtubeSubscriptions(page?: string, force = false) { return this.call<YouTubePage<YouTubeChannel>>('GET', endpoint('youtube/subscriptions', page || force ? { ...(page ? { page } : {}), ...(force ? { force } : {}) } : undefined)); }
  youtubeVideos(channel?: string, q?: string, page?: string, favoritesOnly = false, force = false) {
    return this.call<YouTubePage<YouTubeVideo>>('GET', endpoint('youtube/videos', { ...(force ? { force } : {}), ...(channel ? { channel } : {}), ...(q ? { q } : {}), ...(page ? { page } : {}), ...(favoritesOnly ? { favorites_only: true } : {}) }));
  }
  youtubeLibrary(view: 'favorites' | 'history', page?: string) { return this.call<YouTubePage<YouTubeLibraryItem>>('GET', endpoint('youtube/library', {view, ...(page ? {page} : {})})); }
  youtubeQueue(channel?: string) { return this.call<YouTubePage<YouTubeVideo>>('GET', endpoint('youtube/queue', channel ? { after_channel: channel } : undefined)); }
  async changeYouTubeWatchNext(id: string, action: 'hide' | 'add' | 'startfrom', video?: string) {
    const result = await this.call<{updated: boolean}>('PUT', endpoint('youtube/watch-next'), {id, action, video});
    this.invalidate('youtube');
    return result;
  }
  setYouTubeQueue(id: string, add: boolean) { return this.call<{ updated: boolean }>('PUT', endpoint('youtube/queue'), { id, add }); }
  setYouTubeWatched(id: string, value: boolean, launch?: YouTubeVideo) { return this.call<{ updated: boolean }>('PUT', endpoint('youtube/watched'), { id, value, ...(launch && { launched: true, channel: launch.channel_id }) }); }
  setYouTubeChannelFavorite(id: string, value: boolean) { return this.call<{ updated: boolean }>('PUT', endpoint('youtube/favorite'), { id, value }); }
  parentalStatus() { return this.call<ParentalStatus>('GET', endpoint('parental')); }
  async setParentalPin(pin: string, token: string) {
    const result = await this.call<ParentalStatus>('PUT', endpoint('parental'), { pin, token });
    this.clearAdultSession();
    return result;
  }
  async unlockAdult(pin: string) {
    const result = await this.call<{session: string}>('POST', endpoint('parental/unlock'), {pin});
    this.transport.setAdultSession?.(result.session);
    this.invalidate();
  }
  async lockAdult() {
    try { await this.call('DELETE', endpoint('parental/unlock')); } finally { this.clearAdultSession(); }
  }
  clearAdultSession() { this.transport.setAdultSession?.(); this.invalidate(); }
  isAdultUnlocked() { return !!this.transport.getAdultSession?.(); }
  passwordStatus() { return this.call<{ configured: boolean; can_reset: boolean }>('GET', endpoint('password')); }
  setPassword(password: string, token: string) { return this.call<{ configured: boolean; can_reset: boolean }>('PUT', endpoint('password'), { password, token }); }
  health() { return this.call<{ api: number; status: string; version?: string }>('GET', endpoint('health')); }
  portals(signal?: AbortSignal) { return this.call<Portal[]>('GET', endpoint('portals'), undefined, undefined, signal); }
  portalDetails(id: string) { return this.call<PortalDetails>('GET', endpoint('portals/' + encodeURIComponent(id))); }
  createPortal(input: PortalInput) { return this.call<Portal>('POST', endpoint('portals'), input); }
  updatePortal(id: string, input: PortalInput) { return this.call<Portal>('PUT', endpoint('portals/' + encodeURIComponent(id)), input); }
  removePortal(id: string) { return this.call<{ updated: boolean }>('DELETE', endpoint('portals/' + encodeURIComponent(id))); }
  disconnectPortal(id: string) { return this.call<Connection>('DELETE', endpoint('portals/' + encodeURIComponent(id) + '/connection')); }
  profiles() { return this.call<ServerProfile[]>('GET', endpoint('profiles')); }
  createProfile(name: string) { return this.call<ServerProfile>('POST', endpoint('profiles'), { name }); }
  renameProfile(id: number, name: string) { return this.call<{ updated: boolean }>('PUT', endpoint('profiles/' + id), { name }); }
  capabilities() { return this.call<Record<string, boolean | number>>('GET', endpoint('capabilities')); }
  localFolders(handle?:string,offset=0) {
    return this.call<{location:string;selectable:boolean;more:boolean;items:{name:string;handle:string}[]}>('GET',endpoint('local-library/folders',{...(handle?{handle}:{}),offset}));
  }
  localEdits(kind:string,id:string) {
    return this.call<{base:Record<string,unknown>;edits:Record<string,unknown>}>('GET',endpoint('local-library/details/'+kind+'/'+encodeURIComponent(id)));
  }
  saveLocalEdits(kind:string,id:string,body:Record<string,unknown>) {
    return this.call('PUT',endpoint('local-library/details/'+kind+'/'+encodeURIComponent(id)),body);
  }
  localAccess(){return this.call<{items:{client:string;level:number}[]}>('GET',endpoint('local-library/access'));}
  setLocalAccess(client:string,level:number){return this.call('PUT',endpoint('local-library/access'),{client,level});}
  saveCategory(body:{label:string;kind:string;folder?:string;revision?:number},id?:string){
    return this.call(id?'PUT':'POST',endpoint('local-library/roots'+(id?'/'+encodeURIComponent(id):'')),body);
  }
  removeCategory(root:LocalLibraryRoot){
    return this.call('DELETE',endpoint('local-library/roots/'+encodeURIComponent(root.id),{revision:root.revision??0}));
  }
  localLibraryRoots() { return this.call<{items:LocalLibraryRoot[]}>('GET', endpoint('local-library/roots')); }
  scanLocalLibrary(id:string) { return this.call<{job:string;state:string}>('POST', endpoint(`local-library/roots/${encodeURIComponent(id)}/scan`), {}); }
  cancelLocalLibraryScan(job:string) { return this.call<{job:string;state:string}>('DELETE', endpoint(`local-library/scans/${encodeURIComponent(job)}`)); }
  localCatalog(kind:'movie'|'series',category?:string,q='',offset=0,limit=50,sort:BrowseOrder='name',pinFavorites=true) { return this.call<{items:ServerItem[];total:number;limit:number;revision:string}>('GET', endpoint('catalog',{kind,sort,pin_favorites:pinFavorites,source:category?'local':'all',...(category&&{category}),...(q&&{q}),offset,limit})); }
  localDetails(kind:'movie'|'series',id:string) { return this.call<LocalTitle>('GET', endpoint('details',{kind,id,source:'local'})); }
  connection(id: string, connect = false) {
    return this.call<Connection>(connect ? 'POST' : 'GET', endpoint('portals/' + encodeURIComponent(id) + '/connection'), connect ? {} : undefined);
  }
  categories(kind: ServerKind) { return this.call<ServerCategory[]>('GET', endpoint('categories', { kind })); }
  catalogCounts(kind: ServerKind) { return this.call<CatalogCounts>('GET', endpoint('catalog/counts', { kind })); }
  syncCatalog() { return this.call<{ scheduled: boolean }>('POST', endpoint('catalog/sync'), {}); }
  syncCatalogScope(kind:ServerKind,category:string,intent:'browse'|'refresh') {
    return this.call<{id:string;status:CatalogJobStatus}>('POST',endpoint('catalog/sync'),{kind,...(category&&{category}),intent});
  }
  catalogJob(id:string,signal?:AbortSignal) {
    return this.call<CatalogJobStatus>('GET',endpoint('catalog/sync/'+encodeURIComponent(id)),undefined,undefined,signal);
  }
  withdrawCatalogJob(id:string) {
    return this.call<{withdrawn:boolean}>('DELETE',endpoint('catalog/sync/'+encodeURIComponent(id)));
  }
  categoryVisibility(kind: ServerKind, id: string, hidden: boolean) {
    return this.call<{ updated: boolean }>('PUT', endpoint('categories',id.startsWith('local:')?{source:'local'}:undefined), { kind, id:id.startsWith('local:')?id.slice(6):id, hidden });
  }
  refresh(kind: ServerKind, category?: string) {
    return this.call<{ count: number }>('POST', endpoint('catalog/refresh'), { kind, ...(category === undefined ? {} : { category }) });
  }
  hasBrowsePage(kind: ServerKind, category: string, sort: BrowseOrder, pinFavorites: boolean, offset: number, limit: number) {
    const path = category === 'favorites' ? favoritesPath(kind, offset, false, sort)
      : catalogPath(kind, offset, category || undefined, '', limit, sort, pinFavorites);
    return (this.reads.get(path)?.expires ?? 0) > Date.now();
  }
  catalog(kind: ServerKind, offset = 0, category?: string, q = '', limit = 100, sort: BrowseOrder = 'name', pinFavorites = true, signal?: AbortSignal) {
    return this.call<{ items: ServerItem[]; limit: number }>('GET', catalogPath(kind, offset, category, q, limit, sort, pinFavorites), undefined, undefined, signal);
  }
  catalogWindow(kind:ServerKind,category:string,q:string,offset:number,sort:BrowseOrder,pinFavorites:boolean,revision?:string,signal?:AbortSignal){
    // Windows are owned by the bounded viewport cache, not the general read cache.
    return this.request<CatalogWindow>('GET',endpoint('catalog',{kind,...(category&&{category}),q,offset,limit:100,sort,pin_favorites:pinFavorites,window:true,...(revision&&{revision})}),undefined,undefined,signal);
  }
  catalogStatus(kind:ServerKind,category:string,signal?:AbortSignal){
    return this.call<CatalogJobStatus>('GET',endpoint('catalog/status',{kind,...(category&&{category})}),undefined,undefined,signal);
  }
  catalogIndex(kind: ServerKind, category: string, sort: BrowseOrder, pinFavorites: boolean, signal?: AbortSignal, window?: {offset:number;limit:number;revision?:string}) {
    return this.call<CatalogIndex>('GET', endpoint('catalog/index', { kind, sort, pin_favorites: pinFavorites, ...(category && {category}),
      ...(window && {offset:window.offset,limit:window.limit,...(window.revision && {revision:window.revision})}) }), undefined, undefined, signal);
  }
  catalogItems(kind: ServerKind, category: string, sort: BrowseOrder, pinFavorites: boolean, revision: string, ids: string[], signal?: AbortSignal) {
    return this.call<{ items: ServerItem[] }>('POST', endpoint('catalog/items'),
      { kind, sort, pin_favorites: pinFavorites, ...(category && {category}), revision, ids }, undefined, signal);
  }
  resultWindow(view:'favorites'|'search',kind:ServerKind|undefined,q:string,offset:number,sort:BrowseOrder,revision?:string,signal?:AbortSignal){
    return this.request<CatalogWindow>('GET',endpoint(view,{...(kind&&{kind}),q,offset,limit:100,sort,window:true,...(revision&&{revision})}),undefined,undefined,signal);
  }
  search(q: string, offset = 0, limit = 100, kind?:ServerKind, signal?:AbortSignal) {
    return this.call<{ items: ServerItem[]; limit: number }>('GET', endpoint('search', { q, offset, limit, ...(kind&&{kind}) }),undefined,undefined,signal);
  }
  details(kind: ServerKind, id: string, signal?: AbortSignal) { return this.call<{ details: string; artwork?: string | null }>('GET', endpoint('details', { kind, id }), undefined, undefined, signal); }
  epg(id: string, force = false, signal?: AbortSignal) {
    return this.guide<Guide>('epg', { id }, force, signal);
  }
  series(id: string, signal?: AbortSignal) { return this.call<Series>('GET', endpoint('series', { id }), undefined, undefined, signal); }
  refreshSeries(id: string) { return this.call<{ count: number }>('POST', endpoint('series'), { id }); }
  browseSeries(id: string, newestFirst: boolean, signal?: AbortSignal) {
    return this.call<Series>('GET', endpoint('series', { id, browse: 'true', force: 'true', newest_first: String(newestFirst) }), undefined, undefined, signal);
  }
  refreshSeriesScope(id: string, season?: string, force = false, full = false, newestFirst = true) {
    return this.call<{scheduled: boolean; id?: string; status: SeriesRefresh}>('POST', endpoint('series'), {id, browse:true, season, force, full, newest_first: newestFirst});
  }
  cancelSeriesRefresh(id: string) {
    return this.call<{withdrawn: boolean}>('DELETE', endpoint('series/refresh/' + encodeURIComponent(id)));
  }
  adjacentLiveChannel(id: string, category: string, sort: BrowseOrder, pinFavorites: boolean, filter: string, previous: boolean) {
    return this.call<ServerItem | null>('GET', endpoint('live/adjacent', {
      id, sort, pin_favorites: String(pinFavorites), previous: String(previous),
      ...(category && { category }), ...(filter && { filter }),
    }));
  }
  favorites(kind?: ServerKind, offset = 0, force = false, sort: BrowseOrder = 'name', signal?: AbortSignal, limit?:number) {
    return this.call<ServerItem[]>('GET', favoritesPath(kind, offset, force, sort,limit), undefined, undefined, signal);
  }
  favorite(kind: ServerKind, id: string, value: boolean, source?:string) {
    return this.call<{ updated: boolean }>('PUT', endpoint('favorites'), { kind, id, value, ...(source==='local'?{source}:{}) });
  }
  history(view: 'recent' | 'live' | 'resume' | 'next' = 'recent', after?: { after_series: string } | { after_download: string }) {
    return this.call<HistoryRow[]>('GET', endpoint('history', { view, ...after }));
  }
  async historyPage(offset: number, kind?: ServerKind) {
    const result = await this.call<{items: HistoryRow[]; next_offset: number | null} | HistoryRow[]>('GET', endpoint('history', {view: 'recent', offset, ...(kind ? {kind} : {})}));
    // Older servers return the legacy fixed-size array.
    return Array.isArray(result) ? {items: result, next_offset: null} : result;
  }
  clearLiveHistory(id: string) { return this.call<{ updated: boolean }>('PUT', endpoint('watch'), { kind: 'clear_live_history', id }); }
  watch(kind: ServerKind, id: string) { return this.call<ServerItem>('GET', endpoint('watch', { kind, id })); }
  refreshWatchNext() {
    return this.call<{scheduled:boolean; id:string}>('POST',endpoint('watch-next/refresh'),{});
  }
  cancelWatchNextRefresh(id:string) {
    return this.call<{withdrawn:boolean}>('DELETE',endpoint('watch-next/refresh/'+encodeURIComponent(id)));
  }
  changeWatchNext(id: string, action: 'hide' | 'restore' | 'latest' | 'add',source?:string) { return this.call<{updated: boolean}>('PUT', endpoint('watch-next',source==='local'?{source}:undefined), {id, action}); }
  localMark(kind:'movie'|'series'|'season'|'episode',id:string,watched:boolean,season?:string,episode?:string){
    return this.call('PUT',endpoint('watch',{source:'local'}),{kind,id,watched,season,episode});
  }
  markMovie(id: string, watched: boolean,source?:string) { return this.call<{ updated: boolean }>('PUT', endpoint('watch',source==='local'?{source}:undefined), { kind: 'movie', id, watched }); }
  startFrom(id: string, season: string, episode: string) {
    return this.call('PUT', endpoint('watch'), { kind: 'startfrom', id, season, episode });
  }
  dismissResume(row: HistoryRow) {
    const target = row.episode ? { id: row.catalog_id, season: row.episode[1], episode: row.episode[2] } : { id: row.item.id };
    return this.call('PUT', endpoint('watch',row.item.source==='local'?{source:'local'}:undefined), { kind: 'dismiss', ...target });
  }
  markEpisode(id: string, season: string, episode: string, watched: boolean) {
    return this.call<{ updated: boolean }>('PUT', endpoint('watch'), { kind: 'episode', id, season, episode, watched });
  }
  markSeason(id: string, season: string, watched: boolean) {
    return this.call<{ updated: boolean }>('PUT', endpoint('watch'), { kind: 'season', id, season, watched });
  }
  markSeries(id: string, watched: boolean) {
    return this.call<{ updated: boolean }>('PUT', endpoint('watch'), { kind: 'series', id, watched });
  }
  archive(id: string, date: string, force = false, signal?: AbortSignal) {
    return this.guide<ArchiveGuide>('catchup', { id, date }, force, signal);
  }

  private async guide<T>(name: 'epg' | 'catchup', query: Record<string, string>, force: boolean, signal?: AbortSignal) {
    const path = endpoint(name, name === 'epg' ? { ...query, force: false } : query);
    return this.read<T>(path, signal, force ? endpoint(name, { ...query, force: true }) : undefined);
  }
  catchupWindow(options: CatchupOptions & { offset: number; revision?: string; anchor?: string }, signal?: AbortSignal) {
    const { revision, anchor, ...query } = options;
    return this.request<CatalogWindow>('GET', endpoint('catchup/channels', {
      window: true, limit: 100, ...query, ...(revision && { revision }), ...(anchor && { anchor }),
    }), undefined, undefined, signal);
  }
  catchupChannels(options: CatchupOptions = {}, signal?: AbortSignal) {
    return this.call<{items: ServerItem[]}>('GET', endpoint('catchup/channels', Object.keys(options).length ? options : undefined), undefined, undefined, signal);
  }
  catchupRefreshStatus() { return this.call<{running: boolean}>('GET', endpoint('catchup/refresh')); }
  refreshCatchup() { return this.call<{running: boolean}>('POST', endpoint('catchup/refresh'), {}); }
  transfers() { return this.call<{items: Transfer[]}>('GET', endpoint('transfers')); }
  enqueueTransfer(selection: TransferSelection) { return this.call<{id?: number; added?: number}>('POST', endpoint('transfers'), selection); }
  changeTransfer(id: number, action: 'stop' | 'retry') { return this.call<{updated: boolean}>('PUT', endpoint('transfers/' + id), { action }); }
  removeTransfer(id: number) { return this.call<{updated: boolean}>('DELETE', endpoint('transfers/' + id)); }
  start(selection: Selection, key: string, browser = false) { return this.call<Lease>('POST', endpoint(browser ? 'browser/playback' : 'playback'), selection, key); }
  checkpoint(id: number, progress: Checkpoint, key?: string) { return this.call<{ updated: boolean }>('PUT', endpoint('playback/' + id), progress, key); }
  stop(id: number) { return this.call<{ closed: boolean }>('DELETE', endpoint('playback/' + id)); }
}
