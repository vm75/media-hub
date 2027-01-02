import { expect, test } from '@playwright/test';
import type { PlayerCommand, PlayerState } from '../src/contracts';

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as any;
    const requests: any[] = [], commands: any[] = [];
    let favorite = false;
    let remoteStatus = { enabled: false, connected: false, name: 'Living Room', boot: false,
      backgroundLaunch: false, deviceId: '', pendingRevocations: [] as string[] };
    let holdRemote = false;
    const profiles: any[] = JSON.parse(localStorage.getItem('test-profiles') ?? 'null') ??
      [{ id: 1, account: 'test', client: 'tv', name: 'Test profile', default: true }];
    let hidden = false;
    let mediaScheme = 'https';
    let heldPlayback: (() => void) | undefined;
    let holdPlayback = false;
    let heldWatched: (() => void) | undefined;
    let holdWatched = false;
    let watchedMovie = localStorage.getItem('test-watched-titles') === '1';
    let liveHistoryCleared = false;
    const catchupFavorites = new Set<string>();
    let passwordConfigured = false;
    let parentalPin = '', adultUnlocked = false;
    const mockPortals: any[] = [{
      id: 'test', label: 'Test portal', url: 'https://portal.example/stalker_portal', mac: '02:00:00:00:00:01',
      mag520: false, allow_http_media: false, active: true, connected: false, busy: false, can_manage: true,
      configured: { serial: false, device_id: false, device_id2: false, signature: false, prehash: false, hw_version_2: false, adid: false },
    }];
    let ytWatched = false, ytConnected = localStorage.getItem('test-youtube-connected') === '1', ytFail = false, ytQueued = false;
    let ytReauthorizationRequired = false;
    let ytChannelTracked = true, ytChannelFavorite = false;
    let playlistFavorite = false;
    const ytVideo = () => ({ id: 'abcdefghijk', title: 'Test YouTube upload', channel: 'Test YouTube channel', channel_id: 'UC1234567890123456789012', published: '2026-01-01', watched: ytWatched });
    let watchedEpisode = false, watchedNextEpisode = false;
    let watchNextHidden = false;
    let scopedSeasonsLoaded = false, scopedEpisodeLoaded = false;
    const movie = () => ({ kind: 'movie', id: 'm/1', title: 'Authorized test movie', parent: null, position: 43, watched: watchedMovie, favorite,
      artwork: 'https://media.example.test/movie.png' });
    const series = { kind: 'series', id: 's1', title: 'Authorized test series', parent: null, position: 0, watched: localStorage.getItem('test-watched-titles') === '1', favorite: false };
    const channel = { kind: 'live', id: 'l1', title: 'Authorized test channel', parent: null, position: 0, watched: false, favorite: false, portal_favorite: true, channel_number: 247, logo_available: true, catchup: true };
    let archiveScanRunning = false;
    const downloadJobs = [
      {id: 11, title: 'Saved movie', kind: 'movie', state: 'complete', bytes: 1024},
      {id: 12, title: 'Live capture', kind: 'live', state: 'running', bytes: 512},
      {id: 13, title: 'Failed movie', kind: 'movie', state: 'failed', bytes: 0},
      {id: 14, title: 'Stopped capture', kind: 'live', state: 'canceled', bytes: 0},
    ];
    // Read test-specific storage when serving history, not during initialization:
    // Playwright does not guarantee the order of multiple addInitScript callbacks.
    const historyEpisode = (second = false) => ({ item: { ...series, kind: 'episode', title: second ? 'Following test episode' : 'Next test episode', id: second ? 'episode-watch-id-2' : 'episode-watch-id' },
      episode: ['show', 'season/1', second ? 'episode/2' : 'episode/1', localStorage.getItem('test-watch-next-number')], catalog_id: 's1',
      season_number: localStorage.getItem('test-watch-next-number') ? '0' : undefined,
      episode_title: localStorage.getItem('test-watch-next-preview') ?? undefined });
    w.a3Test = { requests, commands, holdRemote() { holdRemote = true; }, failYouTube(value: boolean) { ytFail = value; }, connectYouTube(tracked = true) { ytConnected = true; ytChannelTracked = tracked; },
      requireYouTubeReauthorization() { ytReauthorizationRequired = true; }, useHttp() { mediaScheme = 'http'; }, emit(generation: number, patch: Partial<PlayerState>) {
      w.mediaHubTv.onmessage?.(new MessageEvent('message', { data: JSON.stringify({ generation, state: {
        status: 'playing', positionMs: 47000, durationMs: 100000, bufferedMs: 50000,
        playWhenReady: true, seekable: true, audio: [], subtitles: [], muted: false, rate: 1, aspect: 'fit', ...patch
      } }) }));
    }, holdPlayback() { holdPlayback = true; }, releasePlayback() {
      holdPlayback = false;
      heldPlayback?.();
      heldPlayback = undefined;
    }, holdWatched() { holdWatched = true; }, releaseWatched() {
      holdWatched = false;
      heldWatched?.();
      heldWatched = undefined;
    }, event(topic: string) {
      w.mediaHubServer.onmessage?.(new MessageEvent('message', { data: JSON.stringify({ event: { topic } }) }));
    } };
    w.mediaHubTv = { postMessage(message: string) { commands.push(JSON.parse(message)); } };
    w.mediaHubServer = { postMessage(raw: string) {
      const request = JSON.parse(raw);
      requests.push(request);
      const reply = (value: unknown) => queueMicrotask(() => w.mediaHubServer.onmessage?.(new MessageEvent('message', {
        data: JSON.stringify({ requestId: request.requestId, value })
      })));
      if (['list', 'save'].includes(request.type)) {
        const saved = request.type === 'list' && localStorage.getItem('test-no-grants') ? [] : [{ id: 'grant', label: 'Test grant', url: 'https://example.test' }];
        if (request.type === 'list' && localStorage.getItem('test-slow-grants')) setTimeout(() => reply(saved), 1000);
        else reply(saved);
        return;
      }
      if (request.type === 'openExternal' && ytFail) {
        queueMicrotask(() => w.mediaHubServer.onmessage?.(new MessageEvent('message', {
          data: JSON.stringify({ requestId: request.requestId, error: 'No compatible YouTube app' })
        }))); return;
      }
      if (request.type === 'remoteStatus' || request.type === 'remoteReady') { reply(remoteStatus); return; }
      if (['remoteEnable','remoteDisable','remoteRename','remoteRotate','remoteBoot','remotePermission'].includes(request.type)) {
        const finish = () => {
          switch (request.type) {
            case 'remoteEnable': remoteStatus = { ...remoteStatus, enabled: true, connected: true,
              name: request.name, boot: request.boot, deviceId: 'd'.repeat(64) }; break;
            case 'remoteDisable': remoteStatus = { ...remoteStatus, enabled: false, connected: false,
              boot: false, deviceId: '', pendingRevocations: ['d'.repeat(64)] }; break;
            case 'remoteRename': remoteStatus = { ...remoteStatus, name: request.name }; break;
            case 'remoteBoot': remoteStatus = { ...remoteStatus, boot: request.boot }; break;
            case 'remotePermission': remoteStatus = { ...remoteStatus, backgroundLaunch: true }; break;
          }
          reply(remoteStatus);
        };
        if (holdRemote) { holdRemote = false; w.a3Test.releaseRemote = finish; } else finish();
        return;
      }
      if (request.type !== 'request') { reply({}); return; }
      const url = new URL(request.path, 'https://example.test');
      const path = url.pathname.replace('/api/v1/', '');
      if (request.method === 'PUT' && localStorage.getItem('hold-write') === path) {
        w.a3Test.rejectWrite = () => reply({ status: 503, data: { error: { code: 'busy' } } });
        return;
      }
      const kind = url.searchParams.get('kind');
      let data: any = {};
      let status = 200;
      if (path === 'health') data = { api: 1, status: 'ready', version: localStorage.getItem('test-server-version') === 'legacy' ? undefined : localStorage.getItem('test-server-version') ?? '1.2.3' };
      else if (path === 'capabilities') data = { api: 1, transfers: true, catchup: true, remote_control: true, local_categories:!!localStorage.getItem('test-category-manager'), local_library: localStorage.getItem('test-local-library') !== null, local_library_manage: localStorage.getItem('test-local-library') === 'manage', catalog_index: !!(localStorage.getItem('test-compact-catalog')||localStorage.getItem('test-oversized-catalog')), catalog_window: !!(localStorage.getItem('test-oversized-catalog')||localStorage.getItem('test-live-window')), catchup_window: !!(localStorage.getItem('test-live-window') || localStorage.getItem('test-catchup-window')),
        catchup_tools: !localStorage.getItem('test-legacy-catchup') };
      else if(path==='local-library/folders')data=url.searchParams.has('handle')?{location:'/cinema',selectable:true,items:[]}:{location:'/',items:[{name:'cinema',handle:'opaque'}]};
      else if(path==='local-library/access')data={items:[]};
      else if(path==='local-library/roots'&&localStorage.getItem('test-category-manager')){
        if(request.method==='POST')localStorage.setItem('fixture-label',request.body.label);
        const label=localStorage.getItem('fixture-label');
        data={items:label?[{id:'films',label,kind:'movie',available:true,count:1,state:'completed',revision:1}]:[]};
      }
      else if(['catalog','details'].includes(path)&&url.searchParams.get('source')==='local'){
        const movie={kind:'movie',source:'local',id:'local-film',title:'North Pier',available:true,plot:'Harbor story.',favorite:false,position:0};
        data=path==='details'?movie:{items:[movie],limit:100,total:1};
      }
      else if (path === 'local-library/roots') data = {items:[{id:'films',label:'Family films',kind:'movie',available:true,count:1,state:'idle',examined:0,skipped:0,last_success:null,code:null}]};
      else if (path === 'local-library/roots/films/scan') data = {job:'local-films',state:'complete',count:1,examined:1,skipped:0};
      else if (path === 'collections') data = [];
      else if (path === 'password') {
        if (request.method === 'PUT') {
          if (request.body.token !== 'test-client-token') {
            status = 403; data = { error: { code: 'invalid_client_token', message: 'Invalid client token' } };
          } else {
            passwordConfigured = true;
            data = { configured: passwordConfigured, can_reset: true };
          }
        } else {
          data = { configured: passwordConfigured, can_reset: true };
        }
      }
      else if (path === 'parental') {
        if (request.method === 'PUT') {
          if (request.body.token !== 'test-client-token') {
            status = 403; data = { error: { code: 'invalid_client_token', message: 'Invalid client token' } };
          } else {
            parentalPin = request.body.pin; adultUnlocked = false;
            data = { configured: !!parentalPin, can_reset: true, unlocked: false };
          }
        } else {
          data = { configured: !!parentalPin, can_reset: true, unlocked: adultUnlocked && !!request.adultSession };
        }
      }
      else if (path === 'parental/unlock') {
        if (request.method === 'DELETE') { adultUnlocked = false; data = {unlocked:false}; }
        else if (request.body.pin === parentalPin) { adultUnlocked = true; data = {session:'c'.repeat(64)}; }
        else status = 403;
      }
      else if (path === 'portals') {
        if (request.method === 'POST') {
          const isHttp = String(request.body.url || '').toLowerCase().startsWith('http://');
          const created = {
            id: 'portal_' + (mockPortals.length + 1),
            label: request.body.label, url: request.body.url, mac: request.body.mac, mag520: !!request.body.mag520,
            allow_http_media: isHttp && !!request.body.allow_http_media,
            timezone: request.body.timezone ?? null, user_agent: request.body.user_agent ?? null,
            hw_version: request.body.hw_version ?? null, image_version: request.body.image_version ?? null,
            portal_version: request.body.portal_version ?? null, media_user_agent: request.body.media_user_agent ?? null,
            active: false, connected: false, busy: false, can_manage: true,
            configured: {
              serial: !!request.body.serial, device_id: !!request.body.device_id, device_id2: !!request.body.device_id2,
              signature: !!request.body.signature, prehash: !!request.body.prehash, hw_version_2: !!request.body.hw_version_2,
              adid: !!request.body.adid,
            },
          };
          mockPortals.push(created);
          data = { id: created.id, label: created.label, url: created.url, active: false, connected: false, busy: false, can_manage: true, allow_http_media: created.allow_http_media };
        } else {
          data = mockPortals.map(p => ({ id: p.id, label: p.label, url: p.url, catalog_generation: localStorage.getItem('test-generation') ?? '1', active: p.active, connected: p.connected, busy: p.busy, can_manage: p.can_manage, allow_http_media: !!p.allow_http_media }));
        }
      }
      else if (/^portals\/[^/]+\/connection$/.test(path)) {
        const portalId = path.split('/')[1];
        const target = mockPortals.find(p => p.id === portalId);
        if (!target) { status = 403; }
        else if (request.method === 'POST') {
          for (const p of mockPortals) { p.active = p.id === portalId; p.connected = p.id === portalId; }
          data = { connected: true };
        } else if (request.method === 'DELETE') {
          if (target.active) target.connected = false;
          data = { connected: false };
        } else {
          data = { connected: target.connected, busy: false };
        }
      }
      else if (/^portals\/[^/]+$/.test(path)) {
        if (localStorage.getItem('test-fail-settings')) {
          localStorage.removeItem('test-fail-settings');
          reply({status:503,data:{error:{code:'server_error'}}});
          return;
        }
        const portalId = path.split('/')[1];
        const target = mockPortals.find(p => p.id === portalId);
        if (!target) { status = 403; }
        else if (request.method === 'PUT') {
          const isHttp = String(request.body.url || '').toLowerCase().startsWith('http://');
          Object.assign(target, {
            label: request.body.label, url: request.body.url, mac: request.body.mac, mag520: !!request.body.mag520,
            allow_http_media: isHttp && !!request.body.allow_http_media,
            timezone: request.body.timezone ?? null, user_agent: request.body.user_agent ?? null,
            hw_version: request.body.hw_version ?? null, image_version: request.body.image_version ?? null,
            portal_version: request.body.portal_version ?? null, media_user_agent: request.body.media_user_agent ?? null,
          });
          data = { id: target.id, label: target.label, url: target.url, active: target.active, connected: target.connected, busy: false, can_manage: true, allow_http_media: target.allow_http_media };
        } else {
          data = {
            id: target.id, label: target.label, url: target.url, mac: target.mac, mag520: target.mag520,
            allow_http_media: !!target.allow_http_media,
            timezone: target.timezone ?? null, user_agent: target.user_agent ?? null,
            hw_version: target.hw_version ?? null, image_version: target.image_version ?? null,
            portal_version: target.portal_version ?? null, media_user_agent: target.media_user_agent ?? null,
            configured: target.configured,
          };
        }
      }
      else if (path === 'profiles') {
        if (request.method === 'POST') {
          data = { id: profiles.length + 1, account: 'test', client: 'tv', name: request.body.name, default: false };
          profiles.push(data);
          localStorage.setItem('test-profiles', JSON.stringify(profiles));
        } else data = profiles;
      }
      else if (path.startsWith('profiles/') && request.method === 'PUT') {
        profiles.find(p => p.id === Number(path.split('/')[1])).name = request.body.name;
        localStorage.setItem('test-profiles', JSON.stringify(profiles));
        data = { updated: true };
      }
      else if (path === 'youtube/status') data = { configured: true, connected: ytConnected, can_manage: true, pending: false,
        reauthorization_required: ytReauthorizationRequired && !ytConnected };
      else if (path === 'youtube/connect') data = { url: 'https://www.google.com/device', user_code: 'ABCD-EFGH', expires_seconds: 300 };
      else if (path === 'youtube/playlists') data = {total:2, items:[
        {id:'LL', title:'Liked videos'}, {id:'PLtest', title:'My lectures', video_count:2, favorite:playlistFavorite}
      ]};
      else if (path === 'youtube/playlist-items') data = {items:[0,1].map(position => ({
        ...ytVideo(), entry_id:'entry' + position, position
      }))};
      else if (path === 'youtube/playlist-favorite') {
        playlistFavorite = request.body.value;
        data = {updated:true};
      }
      else if (path === 'youtube/subscriptions') data = { total:3, items: [
        { id: 'UC1234567890123456789012', title: 'Test YouTube channel', favorite:ytChannelFavorite, watch_next_tracked:ytChannelTracked, video_count:1234 },
        { id: 'UC0000000000000000000000', title: 'Empty channel', video_count:0 },
        { id: 'UC1111111111111111111111', title: 'Unknown count channel', video_count:null, played_at:100 }
      ] };
      else if (path === 'youtube/watch-next') {
        if (request.body.action === 'latest') ytWatched = true;
        else ytChannelTracked = request.body.action !== 'hide';
        data = {updated:true};
      }
      else if (path === 'youtube/favorite') {
        if(request.body.id === 'UC1234567890123456789012') ytChannelFavorite = request.body.value;
        data = {updated:true};
      }
      else if (path === 'youtube/library') {
        const history=url.searchParams.get('view')==='history';
        const items=[];
        if(history && ytWatched) items.push({...ytVideo(),kind:'video',watched_at:ytWatched?1767225600:null});
        if(!history && ytChannelFavorite) items.push({kind:'channel',id:'UC1234567890123456789012',title:'Test YouTube channel',favorite:true,updated:1767225600});
        data={items:request.profileId===2?[]:items};
      }
      else if (path === 'youtube/videos') data = { items: url.searchParams.get('favorites_only') === 'true' && !ytChannelFavorite ? [] : [
        ytVideo(), ...(url.searchParams.has('channel') ? [{ ...ytVideo(), id: 'olderupload', title: 'Older upload', published: '2025-01-01', watched: false }] : [])
      ] };
      else if (path === 'youtube/watched') { ytWatched = request.body.value; if (ytWatched) ytQueued = false; data = { updated: true }; }
      else if (path === 'youtube/queue') {
        if (request.method === 'PUT') { ytQueued = request.body.add; data = { updated: true }; }
        else if (ytWatched && url.searchParams.get('after_channel') === ytVideo().channel_id) data = {items:[{ ...ytVideo(), id:'newerupload', title:'Newer upload', watched:false, automatic_next:true }]};
        else data = { items: ytConnected && !ytWatched && ytChannelTracked ? [{ ...ytVideo(), automatic_next: true }] : [] };
      }
      else if (path === 'history') {
        const view = url.searchParams.get('view');
        data = view === 'resume' && !watchedMovie ? [
            { item: movie(), episode: null },
            ...(localStorage.getItem('test-resume-series') ? [{
              ...historyEpisode(),
              item: { ...historyEpisode().item, title: 'Authorized test series · Episode 1', position: 43,
                artwork: 'https://media.example.test/series.png' },
            }] : []),
          ]
          : view === 'next' && !watchNextHidden && !watchedEpisode && !localStorage.getItem('test-scoped-jump') ? [historyEpisode()]
          : view === 'next' && !watchNextHidden && (localStorage.getItem('test-watch-next-two') || localStorage.getItem('test-scoped-jump')) && !watchedNextEpisode ? [historyEpisode(true)]
          : view === 'live' && !liveHistoryCleared && localStorage.getItem('test-recent-live') ? [{ item: channel, episode: null }]
          : view === 'recent' && localStorage.getItem('test-history-mixed') ? [{ item: movie(), episode: null, last_played: 1767200000 }, { item: channel, episode: null, last_played: 1767300000 }]
          : view === 'live' && localStorage.getItem('test-recent-long') ? [{ item: { ...channel,
            title: 'ExtremelyLongChannelNameWithoutAnyWhitespace', logo_available: false }, episode: null }] : [];
        if (request.profileId === 2) data = [];
        if (url.searchParams.has('offset') && localStorage.getItem('test-history-pages')) {
          const offset = Number(url.searchParams.get('offset'));
          const total = kind === 'live' ? 2 : kind === 'series' ? 0 : 120;
          data = {items: Array.from({length: Math.max(0, Math.min(50,total-offset))}, (_, i) => ({
            item: {...(kind === 'live' ? channel : movie()), id: 'history-'+(offset+i), title: 'History '+(offset+i)},
            episode:null,last_played:1000-offset-i
          })),next_offset:offset+50<total?offset+50:null};
        }
        if (view === 'next' && watchedEpisode && url.searchParams.has('after_series') && data.length) {
          data.unshift({ ...historyEpisode(), catalog_id: 'other', item: { ...historyEpisode().item, title: 'Different show' } });
        }
        if (view === 'next') { setTimeout(() => reply({ status, data }), 700); return; }
      }
      else if (path === 'categories') {
        if (request.method === 'PUT') { hidden = request.body.hidden; data = { updated: true }; }
        else data = [{ id: 'one', name: 'Test category', hidden }];
      }
      else if (path === 'catalog/counts') {
        const count = kind==='live'&&localStorage.getItem('test-live-window')?1200:kind === 'movie' && localStorage.getItem('test-large-catalog') ? 2500 : 1;
        data = { all: hidden ? 0 : count, favorites: favorite && !hidden ? 1 : 0, categories: hidden ? {} : { one: count } };
      }
      else if (path === 'catalog/index' && localStorage.getItem('test-oversized-catalog')) {
        data={bounded:false,complete:true,available:44000,items:[]};
      }
      else if (path === 'catalog/index' && localStorage.getItem('test-compact-catalog')) {
        data={bounded:true,complete:true,available:6000,revision:'a'.repeat(64),items:Array.from({length:6000},(_,i)=>({id:'m'+i,title:'Compact movie '+String(i).padStart(4,'0')}))};
      }
      else if (path === 'catalog/items' && localStorage.getItem('test-compact-catalog')) {
        data={items:request.body.ids.map((id:string)=>({...movie(),id,title:'Compact movie '+id.slice(1).padStart(4,'0')}))};
      }
      else if (path === 'catchup/channels' && url.searchParams.get('window') === 'true') {
        const q = url.searchParams.get('q')?.trim().toLowerCase() ?? '';
        const sort = url.searchParams.get('sort') ?? 'channel_number';
        const pin = url.searchParams.get('pin_favorites') !== 'false';
        const rows = Array.from({length:1200}, (_, index) => {
          const id = 'l' + (index + 1);
          return {...channel, id, title:'Window channel ' + String(index).padStart(4, '0'),
            channel_number:index + 1, catchup:true, favorite:catchupFavorites.has(id)};
        }).filter(item => item.title.toLowerCase().includes(q));
        rows.sort((a, b) => (pin ? Number(b.favorite) - Number(a.favorite) : 0)
          || (sort.endsWith('_desc') ? b.channel_number - a.channel_number : a.channel_number - b.channel_number));
        const rank = rows.findIndex(item => item.id === url.searchParams.get('anchor'));
        const offset = rank < 0 ? Number(url.searchParams.get('offset')) : Math.floor(rank / 100) * 100;
        const revision = JSON.stringify([q, sort, pin, [...catchupFavorites]]);
        const previous = url.searchParams.get('revision');
        const conflicts = Number(localStorage.getItem('test-catchup-conflicts') ?? 0);
        if (previous && (previous !== revision || conflicts)) {
          if (conflicts) localStorage.setItem('test-catchup-conflicts', String(conflicts - 1));
          reply({status:409,data:{error:{code:'catalog_revision_changed'}}}); return;
        }
        data = {total:rows.length, revision, limit:100, offset, anchor:rank < 0 ? null : rank, items:rows.slice(offset, offset + 100)};
        if (q === '0001') { w.a3Test.releaseOldCatchup = () => reply({status,data}); return; }
      }
      else if (path==='catalog' && url.searchParams.get('window')==='true' && localStorage.getItem('test-live-window')){
        const offset=Number(url.searchParams.get('offset')||0);
        data={total:1200,revision:'c'.repeat(64),limit:100,offset,items:Array.from({length:Math.min(100,1200-offset)},(_,j)=>({...channel,id:'l'+(offset+j+1),title:'Window channel '+String(offset+j).padStart(4,'0'),channel_number:offset+j+1,catchup:true}))};
      }
      else if (path === 'catalog' && url.searchParams.get('window')==='true' && localStorage.getItem('test-oversized-catalog')){
        const offset=Number(url.searchParams.get('offset')||0),q=url.searchParams.get('q')||'';
        const matching=q==='43999'?[43999]:Array.from({length:44000},(_,i)=>i);
        data={total:matching.length,revision:'b'.repeat(64),limit:100,items:matching.slice(offset,offset+100).map(i=>({...movie(),id:'m'+i,title:'Window movie '+String(i).padStart(5,'0')}))};
        if (favorite) { setTimeout(() => reply({ status, data }), 500); return; }
      }
      else if (path === 'catalog') {
        const items = [kind === 'movie' ? movie() : kind === 'series' ? series
          : localStorage.getItem('test-catchup-window') ? {...channel, id:'l205', title:'Window channel 0204', catchup:true} : channel];
        if (kind === 'live' && localStorage.getItem('test-second-catchup-channel')) {
          items.push({ ...channel, id: 'l2', title: 'Second archived channel', channel_number: 248, catchup: true });
        }
        if (kind === 'movie' && localStorage.getItem('test-large-catalog')) {
          const offset = Number(url.searchParams.get('offset') || 0);
          data = { items: Array.from({ length: Math.min(100, Math.max(0, 2500 - offset)) }, (_, i) => ({ ...movie(), id: 'm' + (offset + i), title: 'Movie ' + (offset + i) })), limit: 100 };
          setTimeout(() => reply({ status, data }), 300); return;
        }
        data = { items, limit: 100 };
      }
      else if (path === 'details') {
        if (localStorage.getItem('test-slow-failing-details')) {
          setTimeout(() => reply({status:504,data:{error:{code:'portal_timeout',retryable:true}}}),4500); return;
        }
        data = { details: localStorage.getItem('test-title-info') || 'Real API description' };
      }
      else if (path === 'watch-next' && request.method === 'PUT') {
        if (request.body.id !== 's1' || !['hide', 'restore', 'latest', 'add'].includes(request.body.action)) {
          status = 400; data = { error: { code: 'invalid' } };
        } else {
          if (request.body.action === 'latest') { watchedEpisode = true; watchedNextEpisode = true; }
          else watchNextHidden = request.body.action === 'hide';
          data = { updated: true };
        }
      }
      else if (path === 'watch') {
        if (request.method === 'PUT') {
          if (request.body.kind === 'clear_live_history') liveHistoryCleared = true;
          else if (request.body.kind === 'episode') {
            if (localStorage.getItem('test-watch-next-two') && request.body.episode === 'episode/2') watchedNextEpisode = request.body.watched;
            else watchedEpisode = request.body.watched;
          }
          else watchedMovie = request.body.watched;
          data = { updated: true };
        } else data = kind === 'series' ? { ...series, watch_next_hidden: watchNextHidden, watch_next_tracked: !watchNextHidden } : movie();
      }
      else if (path === 'series' && request.method === 'POST') {
        if (localStorage.getItem('test-scoped-jump')) {
          if (!request.body?.season) {
            setTimeout(() => { scopedSeasonsLoaded = true; reply({ status, data: { scheduled: true, id: 'job-seasons', status: { state: 'complete' } } }); }, 40);
            return;
          }
          if (request.body.season === 'season/1') {
            setTimeout(() => { scopedEpisodeLoaded = true; reply({ status, data: { scheduled: true, id: 'job-s1', status: { state: 'complete' } } }); }, 60);
            return;
          }
          data = { scheduled: false, id: 'job-other', status: { state: 'complete' } };
        }
      }
      else if (path === 'series') data = localStorage.getItem('test-scoped-jump') ? {
        browse: true, complete: scopedSeasonsLoaded && scopedEpisodeLoaded, caught_up: false,
        seasons: [
          ...(scopedSeasonsLoaded ? [{ id: 'season/1', rank: 0, refresh: { state: scopedEpisodeLoaded ? 'complete' : 'queued' } }] : []),
          { id: 'season/2', rank: 1, refresh: { state: 'complete' } },
        ],
        episodes: [
          ...(scopedEpisodeLoaded ? [
            { season: 'season/1', id: 'episode/1', title: 'Episode one', position: 0, watched: true },
            { season: 'season/1', id: 'episode/2', title: 'Episode two', position: 0, watched: false },
          ] : []),
          { season: 'season/2', id: 'episode/3', title: 'Season two premiere', position: 0, watched: false },
        ],
      } : { complete: true, episodes: localStorage.getItem('test-large-episodes') ? Array.from({length:10000}, (_,i) => ({
        season:'season/1', id:'episode/'+i, watch_id:'watch/'+i, title:'Episode '+(i+1), position:0, watched:false, favorite:false,
      })) : localStorage.getItem('test-multi-episodes') ? [
        { season: 'season/1', id: 'episode/1', title: 'Episode one', position: 0, watched: false },
        { season: 'season/1', id: 'episode/2', title: 'Episode two', position: 0, watched: false },
        { season: 'season/2', id: 'episode/3', title: 'Season two premiere', position: 0, watched: false },
      ] : [{ season: 'season/1', id: 'episode/1', title: 'Real episode', position: 0, watched: false }] };
      else if (path === 'epg') {
        const now = Math.floor(Date.now() / 1000);
        data = { programs: [{ start: now - 600, end: now + 1200, title: 'Real program' },
          { start: now + 1200, end: now + 4800, title: 'Next program' }],
          refresh_failed: !!localStorage.getItem('test-busy-guide') && url.searchParams.get('force') !== 'true',
          refresh_message: 'The IPTV portal is handling another request. Retry shortly.' };
      }
      else if (path === 'transfers') {
        const queued = requests.some(req => req.path === '/api/v1/transfers' && req.method === 'POST');
        const recording = requests.some(req => req.path === '/api/v1/transfers' && req.method === 'POST' && req.body?.kind === 'live');
        data = localStorage.getItem('test-download-navigation') ? {items: downloadJobs}
          : request.method === 'POST' ? { id: 1 } : { items: recording ? [{ id: 1, title: channel.title, kind: 'live', state: 'running', bytes: 1024 }] : queued ? [{
          id: 1, title: 'Archived match', kind: 'catchup', state: 'queued', bytes: 0,
          archive: { channel: 'l1', channel_title: channel.title, start: 1700000000 },
        }] : [] };
      }
      else if (localStorage.getItem('test-download-navigation') && request.method === 'DELETE' && path.startsWith('transfers/')) {
        const index = downloadJobs.findIndex(job => String(job.id) === path.split('/')[1]);
        if (index >= 0) downloadJobs.splice(index, 1);
        data = {updated:true};
      }
      else if (path === 'catchup/channels') {
        const items = [channel, ...(localStorage.getItem('test-second-catchup-channel') ? [{ ...channel, id: 'l2', title: 'Second archived channel', channel_number: 248, catchup: true }] : [])];
        data = { items: items.filter(item => item.catchup && item.title.toLowerCase().includes(url.searchParams.get('q')?.toLowerCase() ?? '')) };
      }
      else if (path === 'catchup/refresh') {
        if (request.method === 'POST' && !archiveScanRunning) {
          archiveScanRunning = true;
          window.setTimeout(() => {
            if (localStorage.getItem('test-empty-catchup') && !localStorage.getItem('test-failed-catchup')) channel.catchup = false;
            archiveScanRunning = false;
          }, 500);
        }
        data = { running: archiveScanRunning };
      }
      else if (path === 'catchup') {
        if (url.searchParams.get('force') === 'true' && localStorage.getItem('test-held-catchup')) {
          w.a3Test.failRefresh = () => reply({status:502,data:{error:{code:'portal_error'}}});
          return;
        }
        if (url.searchParams.get('force') === 'true' && localStorage.getItem('test-failed-catchup')) {
          setTimeout(() => reply({status:502,data:{error:{code:'portal_error'}}}), 300); return;
        }
        if (url.searchParams.get('force') === 'true' && localStorage.getItem('test-empty-catchup') && url.searchParams.get('id') === 'l1') {
          const now = Math.floor(Date.now()/1000);
          setTimeout(() => reply({status,data:{items:[{id:'p1',title:'Refreshed recording',start:now-7200,end:now-3600}]}}),300); return;
        }
        if (localStorage.getItem('test-empty-catchup') && url.searchParams.get('id') === 'l1') {
          reply({status, data: {items: []}}); return;
        }
        const now = Math.floor(Date.now() / 1000);
        const items = [{ id: 'p1', title: 'Archived match', start: now - 7200, end: now - 3600 }];
        if (localStorage.getItem('test-second-catchup-channel')) {
          items.push({ id: 'p2', title: 'Archived highlights', start: now - 3600, end: now - 1200 });
        }
        if (localStorage.getItem('test-slow-catchup')) {
          setTimeout(() => reply({status,data:{items}}), 800); return;
        }
        data = { items };
      }
      else if (path === 'search') data = { items: [movie(), series, channel], limit: 100 };
      else if (path === 'live/adjacent') {
        data = url.searchParams.get('category') === 'favorites' && url.searchParams.get('sort') === 'channel_number_desc'
          ? url.searchParams.get('id') === 'l2' ? channel : { ...channel, id: 'l2', title: 'Second favourite channel', channel_number: 248 }
          : null;
      }
      else if (path === 'favorites') {
        if (request.method === 'PUT') {
          if (request.body.kind === 'live' && localStorage.getItem('test-catchup-window')) {
            if (request.body.value) catchupFavorites.add(request.body.id);
            else catchupFavorites.delete(request.body.id);
          } else favorite = request.body.value;
          data = { updated: true };
        }
        else if (localStorage.getItem('test-cycle-favorites')) {
          const second = { ...channel, id: 'l2', title: 'Second favourite channel', channel_number: 248 };
          data = url.searchParams.get('sort') === 'channel_number_desc' ? [second, channel] : [channel, second];
        }
        else {
          const list = favorite || localStorage.getItem('test-history-mixed')
            ? [{ ...movie(), updated: 1767300000 }, { ...channel, updated: 1767100000 }]
            : [{ ...channel, updated: 1767100000 }];
          const sort = url.searchParams.get('sort') || 'name';
          data = [...list].sort((a, b) => sort === 'name_desc' ? b.title.localeCompare(a.title)
            : sort === 'updated' ? (b.updated ?? 0) - (a.updated ?? 0)
            : sort === 'updated_asc' ? (a.updated ?? 0) - (b.updated ?? 0)
            : a.title.localeCompare(b.title));
        }
      }
      else if (path === 'playback') data = { id: 7, url: mediaScheme + '://media.example.test/movie.mp4', user_agent: 'Test media agent', resume: 43, lease_seconds: 120, allow_http_media: !!(mockPortals.find(p => p.active)?.allow_http_media) };
      else if (path === 'playback/7' && request.method === 'PUT' && localStorage.getItem('test-save-failure')) {
        status = 503; data = { error: { code:'server_error' } };
      }
      else if (path === 'playback/7' && request.body?.finished) {
        if (requests.findLast(r => r.path === '/api/v1/playback')?.body.kind === 'series') watchedEpisode = true;
        data = { updated: true };
      }
      else if (path === 'playback/7') data = { updated: true, closed: true };
      else { status = 404; data = { error: { code: 'not_found' } }; }
      if (path === 'playback' && holdPlayback) heldPlayback = () => reply({ status, data });
      else if (path === 'youtube/watched' && holdWatched) heldWatched = () => reply({ status, data });
      else reply({ status, data });
    } };
    localStorage.setItem('media-hub-active-grant', 'grant');
  });
});

test('startup waits for saved connections before showing sign-in or Home', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-slow-grants', '1'));
  await page.goto('/');
  await expect(page.getByText('Loading saved connections…')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Connect to Media Hub server' })).toHaveCount(0);
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  await page.addInitScript(() => localStorage.setItem('test-no-grants', '1'));
  await page.reload();
  await expect(page.getByText('Loading saved connections…')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Connect to Media Hub server' })).toHaveCount(0);
  await expect(page.getByRole('heading', { name: 'Connect to Media Hub server' })).toBeVisible();
});

test('remove a channel from Recently Opened Channels', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-recent-live', '1'));
  await page.goto('/');
  const card = page.getByRole('region', { name: 'Recently Opened Channels' }).getByRole('button', { name: 'Authorized test channel' });
  await expect(card).toBeVisible();
  await card.click({ button: 'right' });
  await page.getByRole('dialog', { name: 'Authorized test channel' }).getByRole('button', { name: 'Remove from Recently Opened Channels' }).click();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests)).toContainEqual(
    expect.objectContaining({ method: 'PUT', path: '/api/v1/watch', body: { kind: 'clear_live_history', id: 'l1' } })
  );
  await expect(card).toHaveCount(0);
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  await expect(page.getByRole('button', { name: /Authorized test channel/ }).first()).toBeVisible();
});

test('native A3 uses server data, sends favourite, and resumes and closes a lease', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByText('Authorized test movie', { exact: true })).toBeVisible();
  await expect(page.getByText('Oppenheimer')).toHaveCount(0);
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await expect(page.locator('#content :focus')).toHaveCount(1);
  const grid = page.locator('.poster-grid');
  const card = grid.getByRole('button', { name: 'Authorized test movie', exact: true });
  const indicator = grid.locator('.favorite-indicator');
  await expect(grid.getByRole('button')).toHaveCount(1);
  await expect(indicator).toHaveAttribute('aria-hidden', 'true');
  await expect(indicator.locator('svg')).toHaveAttribute('fill', 'none');
  await card.focus();
  await page.keyboard.down('Enter');
  const menu = page.getByRole('dialog', { name: 'Authorized test movie' });
  await expect(menu).toBeVisible();
  await page.keyboard.up('Enter');
  await menu.getByRole('button', { name: 'Add to favourites' }).click();
  await expect(indicator).toHaveClass(/is-favorite/);
  await expect(indicator.locator('svg')).toHaveAttribute('fill', 'currentColor');
  await expect(card).toBeFocused();
  await page.getByRole('button', { name: 'Authorized test movie', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Resume movie', exact: true })).toBeFocused();
  await expect(page.getByText('Real API description')).toBeVisible();
  await page.getByRole('button', { name: 'Resume movie', exact: true }).click();
  const commands = () => page.evaluate(() => (window as any).a3Test.commands);
  await expect.poll(commands).toContainEqual(expect.objectContaining({ type: 'load', media: expect.objectContaining({
    url: 'https://media.example.test/movie.mp4', resumeMs: 43000, userAgent: 'Test media agent', serverLease: true, onDemand: true
  }) }));
  const loaded = (await commands()).find((command: PlayerCommand & { generation: number }) => command.type === 'load');
  await page.evaluate(generation => (window as any).a3Test.emit(generation, {}), loaded.generation);
  const forward = page.getByRole('button', { name: 'Forward 10 seconds' });
  await forward.focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('button', { name: 'Mute', exact: true })).toBeFocused();
  await page.keyboard.press('ArrowRight');
  const settings = page.getByRole('button', { name: 'Playback settings' });
  await expect(settings).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(page.getByRole('slider', { name: 'Playback position' })).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect.poll(commands).toContainEqual(expect.objectContaining({ type: 'seekBy', value: 5000 }));
  await page.keyboard.press('ArrowDown');
  await expect(settings).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('ArrowLeft');
  await expect(forward).toBeFocused();
  await page.keyboard.press('Enter');
  await expect.poll(commands).toContainEqual(expect.objectContaining({ type: 'seekBy', value: 10000 }));
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  const requests = () => page.evaluate(() => (window as any).a3Test.requests);
  await expect.poll(requests).toContainEqual(expect.objectContaining({ method: 'PUT', path: '/api/v1/playback/7',
    body: expect.objectContaining({ position: 47, duration: 100 }) }));
  await expect.poll(requests).toContainEqual(expect.objectContaining({ method: 'DELETE', path: '/api/v1/playback/7' }));
});

test('TV remote reaches connection form controls without client ID or media policy option', async ({ page }) => {
  await page.goto('/');
  await page.locator('.profile-control > button').click();
  await page.getByRole('button', { name: 'Choose connection', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Saved connections' })).toBeVisible();

  await expect(page.getByLabel('Client ID', { exact: true })).toHaveCount(0);
  await expect(page.getByRole('checkbox', { name: 'Allow unencrypted provider media and artwork' })).toHaveCount(0);
  const legacyToken = page.getByRole('checkbox', { name: 'Use legacy client token' });
  await page.getByLabel('Server HTTPS URL').fill('https://mediahub.example.net');
  await page.getByLabel('Server HTTPS URL').focus();
  await page.keyboard.press('ArrowDown');
  await expect(legacyToken).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByLabel('Password', { exact: true })).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(legacyToken).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(legacyToken).toBeChecked();
  await page.keyboard.press('ArrowDown');
  const tokenInput = page.getByLabel('Client token', { exact: true });
  await expect(tokenInput).toBeFocused();
  await tokenInput.fill('a'.repeat(64));
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('button', { name: 'Connect', exact: true })).toBeFocused();
});

test('server search, series and live guide are not fixture data', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Search', exact: true }).click();
  await page.getByRole('searchbox', { name: 'Search all media' }).fill('authorized');
  await expect(page.locator('.row-main').filter({ hasText: 'Authorized test series' })).toBeVisible();
  await page.locator('.row-main').filter({ hasText: 'Authorized test series' }).click();
  await expect(page.getByRole('button', { name: 'Real episode', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Real episode', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests)).toContainEqual(expect.objectContaining({
    path: '/api/v1/playback', method: 'POST', body: { kind: 'series', id: 's1', season: 'season/1', episode: 'episode/1' }
  }));
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  const commands = () => page.evaluate(() => (window as any).a3Test.commands);
  const loads = async () => (await commands()).filter((command: PlayerCommand) => command.type === 'load');
  await expect.poll(async () => (await loads()).length).toBe(2);
  const video = page.locator('.live-preview .native-video');
  const status = video.getByRole('status');
  await expect(status).toHaveText('Loading…');
  const frame = (await video.boundingBox())!;
  const label = (await status.boundingBox())!;
  expect(label.x).toBeGreaterThanOrEqual(frame.x);
  expect(label.x + label.width).toBeLessThanOrEqual(frame.x + frame.width);
  expect(label.y).toBeGreaterThanOrEqual(frame.y);
  expect(label.y + label.height).toBeLessThanOrEqual(frame.y + frame.height);
  await page.evaluate(generation => (window as any).a3Test.emit(generation, { status: 'buffering' }), (await loads())[1].generation);
  await expect(status).toHaveText('Buffering…');
  expect(await page.evaluate(() => (window as any).a3Test.requests.some(
    (request: { path?: string }) => request.path?.startsWith('/api/v1/epg?'),
  ))).toBe(false);
  await page.evaluate(generation => (window as any).a3Test.emit(generation, {}), (await loads())[1].generation);
  await expect(page.getByText('Real program')).toBeVisible();
  await expect(page.getByText('Next program')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'All Channels (1)' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Test category', exact: true }).locator('small')).toHaveText('1');
  await expect(page.locator('.channel-number')).toHaveText('247');
  const portalFavorite = page.locator('.channel-list').getByRole('button', { name: 'Add Authorized test channel to favourites' });
  await expect(portalFavorite.locator('svg')).toHaveAttribute('fill', 'none');
  await expect(portalFavorite).toHaveAttribute('aria-pressed', 'false');
  const channel = page.getByRole('button', { name: 'Authorized test channel', exact: true });
  const playChannel = page.locator('.live-title').getByRole('button', { name: 'Play channel', exact: true });
  await expect(page.getByRole('button', { name: 'Playback settings' })).toHaveCount(0);
  await channel.click();
  await expect(page.locator('.live-video')).not.toHaveClass(/tv-fullscreen/);
  await channel.focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('.live-video')).toHaveClass(/tv-fullscreen/);
  await expect(page.getByRole('button', { name: 'Pause live TV' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('.live-video')).not.toHaveClass(/tv-fullscreen/);
  await expect(channel).toBeFocused();
  await playChannel.click();
  await expect(page.locator('.live-video')).toHaveClass(/tv-fullscreen/);
  await expect(page.getByRole('button', { name: 'Pause live TV' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('.live-video')).not.toHaveClass(/tv-fullscreen/);
  await expect(playChannel).toBeFocused();
  expect(await loads()).toHaveLength(2);
  const releases = () => page.evaluate(() => (window as any).a3Test.requests.filter(
    (request: { method?: string; path?: string }) => request.method === 'DELETE' && request.path === '/api/v1/playback/7',
  ).length);
  const previousReleases = await releases();
  const failed = (await loads())[1].generation;
  await page.evaluate(generation => (window as any).a3Test.emit(generation, {
    status: 'error', error: 'The media server returned HTTP 403.',
  }), failed);
  await expect(video.getByRole('alert')).toHaveText('The media server returned HTTP 403.');
  await expect.poll(releases).toBe(previousReleases + 1);
  expect(await page.evaluate(id => (window as any).a3Test.commands.some(
    (command: { type: string; generation: number }) => command.type === 'dispose' && command.generation === id,
  ), failed)).toBe(true);
  await page.evaluate(id => (window as any).a3Test.emit(id, { status: 'playing' }), failed);
  await expect(video.getByRole('alert')).toHaveText('The media server returned HTTP 403.');
  await page.locator('.live-title').getByRole('button', { name: 'Retry', exact: true }).click();
  await expect.poll(async () => (await loads()).length).toBe(3);
  await page.evaluate(() => (window as any).a3Test.event('offline'));
  await expect(page.getByText('Server offline')).toBeVisible();
  await page.evaluate(() => (window as any).a3Test.event('resync'));
  await expect(page.getByText('Server connected')).toBeVisible();
  await page.clock.install();
  const stalled = (await loads())[2].generation;
  await page.evaluate(id => (window as any).a3Test.emit(id, { status: 'playing' }), stalled);
  await page.evaluate(id => (window as any).a3Test.emit(id, { status: 'buffering' }), stalled);
  await page.clock.fastForward(4_000);
  await expect(status).toHaveText('Buffering…');
  await page.clock.fastForward(26_001);
  await expect(video.getByRole('alert')).toContainText('Playback stalled');
  await expect.poll(releases).toBe(previousReleases + 2);
  await page.evaluate(id => (window as any).a3Test.emit(id, { status: 'playing' }), stalled);
  await expect(video.getByRole('alert')).toContainText('Playback stalled');
  await page.locator('.live-title').getByRole('button', { name: 'Retry', exact: true }).click();
  await expect.poll(async () => (await loads()).length).toBe(4);
});

test('fullscreen Live TV cycles through Favourites in the last Live TV sort order', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-cycle-favorites', '1'));
  await page.goto('/');
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  await page.getByRole('button', { name: 'Sort: Recently played' }).click();
  await page.getByRole('button', { name: 'Channel number (descending)' }).click();
  await expect(page.getByRole('button', { name: 'Sort: Channel number (descending)' })).toBeVisible();
  await page.getByRole('link', { name: 'Favourites', exact: true }).click();
  await page.locator('.rows').getByRole('button', { name: /Second favourite channel/ }).first().click();
  const player = page.locator('.live-video.tv-fullscreen');
  await expect(player.getByRole('heading')).toContainText('Second favourite channel');
  await expect(player.getByRole('button', { name: 'Back', exact: true })).toHaveAttribute('tabindex', '-1');
  await expect(player.getByRole('button', { name: 'Pause live TV' })).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(player.getByRole('heading')).toContainText('Authorized test channel');
  await page.keyboard.press('ArrowUp');
  await expect(player.getByRole('heading')).toContainText('Second favourite channel');
  await expect(player.getByRole('button', { name: 'Pause live TV' })).toBeFocused();
  await player.getByRole('button', { name: 'Next channel' }).click();
  await expect(player.getByRole('heading')).toContainText('Authorized test channel');
  await expect(player.getByRole('button', { name: 'Next channel' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(player.getByRole('heading')).toContainText('Second favourite channel');
  await page.keyboard.press('Escape');
  await expect(player).toBeHidden();
  await expect(page.locator('.rows').getByRole('button', { name: /Second favourite channel/ }).first()).toBeFocused();
});

test('player arrows navigate without cycling and episode buttons and media keys switch episodes', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-multi-episodes', '1'));
  await page.goto('/');
  const commands = () => page.evaluate(() => (window as any).a3Test.commands as (PlayerCommand & { generation: number })[]);
  const emitLoaded = async (index: number) => {
    await expect.poll(async () => (await commands()).filter(c => c.type === 'load').length).toBeGreaterThan(index);
    const loads = (await commands()).filter(c => c.type === 'load');
    await page.evaluate(generation => (window as any).a3Test.emit(generation, {}), loads[index].generation);
  };

  // Movie: Up/Down stays between seek and controls without focusing Back or cycling.
  await page.getByRole('button', { name: /Authorized test movie/ }).click();
  await emitLoaded(0);
  const backButton = page.getByRole('button', { name: 'Back', exact: true });
  const seek = page.getByRole('slider', { name: 'Playback position' });
  const pause = page.getByRole('button', { name: 'Pause', exact: true });
  await expect(backButton).toHaveAttribute('tabindex', '-1');
  await expect(pause).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(pause).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(seek).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(seek).toBeFocused();
  await expect(backButton).not.toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();

  // TV Show from details: arrows navigate controls, never change episodes.
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.getByRole('button', { name: 'Authorized test series', exact: true }).click();
  await page.getByRole('button', { name: /^Season 1\b/ }).click();
  await page.getByRole('button', { name: 'Episode two', exact: true }).click();
  await emitLoaded(1);
  const heading = page.locator('.overlay-header h1');
  await expect(heading).toContainText('Authorized test series');
  await expect(heading).toContainText('S01E02 · Episode two');
  await expect(backButton).toHaveAttribute('tabindex', '-1');
  await expect(pause).toBeFocused();

  await page.keyboard.press('ArrowDown');
  await expect(pause).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(seek).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(seek).toBeFocused();
  await expect(heading).toContainText('S01E02 · Episode two');
  expect((await commands()).filter(c => c.type === 'load')).toHaveLength(2);
  await page.evaluate(() => window.mediaHubRemoteKey?.('MediaTrackPrevious'));
  await emitLoaded(2);
  await expect(heading).toContainText('S01E01 · Episode one');
  await expect(pause).toBeFocused();

  await expect(page.getByRole('button', { name: 'Previous episode' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Next episode' })).toBeVisible();
  // Previous button clamps at the first episode.
  await page.getByRole('button', { name: 'Previous episode' }).click();
  await pause.focus();
  await page.keyboard.press('ArrowUp');
  await expect(seek).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(heading).toContainText('S01E01 · Episode one');
  expect((await commands()).filter(c => c.type === 'load')).toHaveLength(3);

  // Jumps across seasons and clamps at last episode.
  await page.keyboard.press('ArrowDown');
  await expect(pause).toBeFocused();
  await page.evaluate(() => window.mediaHubRemoteKey?.('MediaTrackNext'));
  await emitLoaded(3);
  await expect(heading).toContainText('S01E02 · Episode two');
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('button', { name: 'Next episode' })).toBeFocused();
  await page.keyboard.press('Enter');
  await emitLoaded(4);
  await expect(heading).toContainText('S02E01 · Season two premiere');
  await page.getByRole('button', { name: 'Next episode' }).click();
  await expect(heading).toContainText('S02E01 · Season two premiere');
  expect((await commands()).filter(c => c.type === 'load')).toHaveLength(5);

  // Back returns directly to series details, skipping cycled episodes.
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: 'Authorized test series', exact: true })).toBeVisible();

  // TV Show launched from Home Watch Next resolves series title on episode jump and returns to Home on Back.
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  const nextCard = page.getByRole('region', { name: 'Watch Next' }).getByRole('button', { name: /Next test episode/ });
  await nextCard.focus();
  await page.keyboard.press('Enter');
  await emitLoaded(5);
  await page.getByRole('button', { name: 'Next episode' }).click();
  await emitLoaded(6);
  await expect(heading).toContainText('Authorized test series');
  await expect(heading).toContainText('S01E02 · Episode two');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  await expect(nextCard).toBeFocused();
});

test('server catalog renders artwork and edits profile category visibility', async ({ page }) => {
  await page.route('**/artwork?*', async route => {
    const requested = new URL(route.request().url());
    expect(requested.searchParams.get('grant')).toBe('grant');
    expect(requested.searchParams.get('url')).toBe('https://media.example.test/movie.png');
    await route.fulfill({ contentType: 'image/png', body: Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a8XcAAAAASUVORK5CYII=', 'base64') });
  });
  await page.goto('/');
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await expect.poll(() => page.locator('.poster-grid .thumbnail').evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(1);
  const categories = page.locator('.categories');
  await categories.getByRole('button', { name: 'Test category' }).click();
  await categories.getByRole('button', { name: 'Edit categories' }).click();
  const editor = page.getByRole('dialog', { name: 'Edit categories' });
  await expect(editor.getByRole('searchbox')).toHaveCount(0);
  await editor.getByRole('checkbox', { name: /Test category/ }).focus();
  await page.keyboard.press('Enter');
  await expect(editor.getByText('Excluded')).toBeVisible();
  await editor.getByRole('button', { name: 'Done' }).click();
  await expect(categories.getByRole('button', { name: 'Test category' })).toHaveCount(0);
  await categories.getByRole('button', { name: 'Edit categories' }).click();
  await editor.getByRole('checkbox', { name: /Test category/ }).check();
  await expect(editor.getByText('Visible', { exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(categories.getByRole('button', { name: 'Test category' })).toBeVisible();
});

test('HTTP VOD requires enabling unencrypted media in HTTP portal settings', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.useHttp());
  await page.getByRole('button', { name: /Authorized test movie/ }).click();
  await expect(page.getByRole('alert')).toContainText('This stream uses HTTP');
  const commands = () => page.evaluate(() => (window as any).a3Test.commands);
  expect((await commands()).filter((command: PlayerCommand) => command.type === 'load')).toHaveLength(0);
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page.getByRole('checkbox', { name: 'Allow unencrypted provider media and artwork' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Edit Test portal', exact: true }).click();
  const editDialog = page.getByRole('dialog', { name: 'Edit portal', exact: true });
  await expect(editDialog.getByRole('checkbox', { name: 'Allow unencrypted provider media and artwork' })).toHaveCount(0);
  await editDialog.getByLabel('Portal URL', { exact: true }).fill('http://portal.example/stalker_portal');
  const setting = editDialog.getByRole('checkbox', { name: 'Allow unencrypted provider media and artwork' });
  await expect(setting).toBeVisible();
  await setting.check();
  await expect(setting).toBeChecked();
  await editDialog.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(editDialog).toHaveCount(0);
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await page.getByRole('button', { name: /Authorized test movie/ }).click();
  await expect.poll(commands).toContainEqual(expect.objectContaining({ type: 'load', media: expect.objectContaining({
    url: 'http://media.example.test/movie.mp4', userAgent: 'Test media agent', onDemand: true
  }) }));
});

for (const entry of ['movie', 'series', 'live'] as const) {
  test(`delayed ${entry} playback sends initial video bounds after native load`, async ({ page }) => {
    await page.goto('/');
    await page.evaluate(() => (window as any).a3Test.holdPlayback());
    if (entry === 'movie') {
      await page.getByRole('button', { name: /Authorized test movie/ }).click();
    } else if (entry === 'series') {
      await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
      await page.getByRole('button', { name: 'Authorized test series', exact: true }).click();
      await page.getByRole('button', { name: 'Real episode', exact: true }).click();
    } else {
      await page.getByRole('link', { name: 'Live TV', exact: true }).click();
      await page.getByRole('button', { name: 'Play channel', exact: true }).click();
    }
    await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests)).toContainEqual(
      expect.objectContaining({ path: '/api/v1/playback', method: 'POST', body: expect.objectContaining({ kind: entry }) }),
    );
    const commands = () => page.evaluate(() => (window as any).a3Test.commands as (PlayerCommand & { generation: number })[]);
    await page.evaluate(async () => {
      // Let the initial ResizeObserver callback and its animation frame run before the lease resolves.
      for (let i = 0; i < 3; i++) await new Promise(requestAnimationFrame);
    });
    const early = await commands();
    await page.evaluate(() => (window as any).a3Test.releasePlayback());
    await expect.poll(commands).toContainEqual(expect.objectContaining({ type: 'setVideoBounds', bounds: expect.objectContaining({
      width: expect.any(Number), height: expect.any(Number),
    }) }));
    expect(early).toEqual([]);
    const sequence = await commands();
    expect(sequence[0].type).toBe('load');
    const update = sequence.find(command => command.type === 'setVideoBounds');
    expect(update?.generation).toBe(sequence[0].generation);
    if (update?.type !== 'setVideoBounds' || !update.bounds) throw new Error('Missing visible video bounds');
    expect(update.bounds.clipHeight).toBeGreaterThan(0);
    if (entry === 'live') {
      expect(sequence[1]).toMatchObject({ type: 'setFullscreen', value: true });
      expect(update.bounds.y).toBe(0);
      expect(update.bounds.height).toBe(await page.evaluate(() => innerHeight));
    }
  });
}

test('Watch Next previews cached episode date and synopsis on focus and hover', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('test-watch-next-preview','Episode 12. 45 min|Tuesday, December 15|A mystery unfolds.'));
  await page.goto('/');
  const next = page.getByRole('region', {name:'Watch Next'});
  const card = next.getByRole('button', {name:'Next test episode'});
  const resume = page.getByRole('region', {name:'Continue Watching'}).getByRole('button', {name:/Authorized test movie/});
  const bubble = page.getByRole('tooltip');
  await expect(card).toBeVisible();
  await expect(card).toContainText('Next: Episode 12. 45 min');
  await card.scrollIntoViewIfNeeded();
  await card.focus();
  await expect(bubble).toBeVisible();
  await expect(bubble).toContainText('Episode 12. 45 min');
  await expect(bubble).toContainText('Tuesday, December 15');
  await expect(bubble).toContainText('A mystery unfolds.');
  const [cardBox,bubbleBox] = await Promise.all([card.boundingBox(),bubble.boundingBox()]);
  expect(bubbleBox!.y + bubbleBox!.height).toBeLessThanOrEqual(cardBox!.y);
  await page.keyboard.press('ArrowUp');
  await expect(resume).toBeFocused();
  await expect(bubble).toHaveCount(0);
  await card.hover();
  await expect(bubble).toBeVisible();
  await page.mouse.move(1,1);
  await expect(bubble).toHaveCount(0);
  const requests = await page.evaluate(() => (window as any).a3Test.requests);
  expect(requests.some((request: {path?: string}) => request.path?.startsWith('/api/v1/series'))).toBe(false);
});

for (const [description, number, expected] of [
  ['Episode 12. 45 min|Tuesday, December 15', '', ['Episode 12. 45 min', 'Tuesday, December 15']],
  ['Episode 12. 45 min||A mystery unfolds.', '', ['Episode 12. 45 min', 'A mystery unfolds.']],
  ['Episode 12. 45 min|A mystery unfolds.', '', ['Episode 12. 45 min', 'A mystery unfolds.']],
  ['Episode 12. 45 min||', '', ['Episode 12. 45 min']],
  ['Episode 12. 45 min', '', ['Episode 12. 45 min']],
  ['', '12', ['S00E12']],
] as const) {
  test(`Watch Next preview displays only available fields: ${description || 'episode number fallback'}`, async ({page}) => {
    await page.addInitScript(({description, number}) => {
      localStorage.setItem('test-watch-next-preview', description);
      localStorage.setItem('test-watch-next-number', number);
    }, {description, number});
    await page.goto('/');
    const card = page.getByRole('region', {name:'Watch Next'}).getByRole('button', {name:'Next test episode'});
    await card.scrollIntoViewIfNeeded();
    await card.focus();
    const bubble = page.getByRole('tooltip');
    await expect(bubble).toBeVisible();
    await expect(bubble.locator(':scope > *')).toHaveText([...expected]);
  });
}

test('Watch Next marks the displayed episode separately from the latest', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('test-watch-next-two', '1'));
  await page.goto('/');
  const next = page.getByRole('region', {name:'Watch Next'});
  const first = next.getByRole('button', {name:'Next test episode'});
  await first.click({button:'right'});
  const menu = page.getByRole('dialog', {name:'Next test episode'});
  await expect(menu.getByRole('button', {name:'Mark current episode as watched'})).toBeFocused();
  await expect(menu.getByRole('button', {name:'Mark latest as watched'})).toBeVisible();
  await expect(menu.getByRole('button', {name:'Remove from Watch Next'})).toBeVisible();
  await menu.getByRole('button', {name:'Mark current episode as watched'}).click();
  const following = next.getByRole('button', {name:'Following test episode'});
  await expect(following).toBeVisible();
  await expect(first).toHaveCount(0);
  const requests = () => page.evaluate(() => (window as any).a3Test.requests);
  await expect.poll(requests).toContainEqual(expect.objectContaining({method:'PUT',path:'/api/v1/watch',body:{kind:'episode',id:'s1',season:'season/1',episode:'episode/1',watched:true}}));
  await following.click({button:'right'});
  await page.getByRole('dialog', {name:'Following test episode'}).getByRole('button', {name:'Mark latest as watched'}).click();
  await expect(following).toHaveCount(0);
  await expect.poll(requests).toContainEqual(expect.objectContaining({method:'PUT',path:'/api/v1/watch-next',body:{id:'s1',action:'latest'}}));
});

test('Home shows ready shelves and long-press marks only the selected title watched', async ({ page }) => {
  await page.goto('/');
  const resume = page.getByRole('region', { name: 'Continue Watching' });
  const next = page.getByRole('region', { name: 'Watch Next' });
  await expect(resume.getByText('Authorized test movie')).toBeVisible();
  await expect(next.getByRole('status', { name: 'Refreshing Watch Next' })).toBeVisible();
  const movie = resume.getByRole('button', { name: /Authorized test movie/ });
  await movie.focus();
  await page.keyboard.press('ArrowUp');
  await expect(movie).toBeFocused();
  await expect(next.getByRole('button', { name: /Next test episode/ })).toBeVisible();
  await page.keyboard.press('ArrowDown');
  await expect(next.getByRole('button', { name: /Next test episode/ })).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(movie).toBeFocused();
  const requests = () => page.evaluate(() => (window as any).a3Test.requests);
  for (const [shelf, title, label, path, body] of [
    [resume, 'Authorized test movie', 'Mark as watched', '/api/v1/watch', { kind: 'movie', id: 'm/1', watched: true }],
    [next, 'Next test episode', 'Mark latest as watched', '/api/v1/watch-next', { id: 's1', action: 'latest' }],
  ] as const) {
    const card = shelf.getByRole('button', { name: new RegExp(title) });
    await card.focus();
    await page.keyboard.down('Enter');
    const dialog = page.getByRole('dialog', { name: title, exact: true });
    await expect(dialog).toBeVisible();
    await page.keyboard.up('Enter');
    expect((await requests()).some((request: { path?: string }) => request.path === '/api/v1/playback')).toBe(false);
    if (label === 'Mark latest as watched') {
      await expect(dialog.getByRole('button', { name: 'Mark current episode as watched', exact: true })).toBeFocused();
      await dialog.getByRole('button', { name: label, exact: true }).focus();
    }
    await expect(dialog.getByRole('button', { name: label, exact: true })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect.poll(requests).toContainEqual(expect.objectContaining({ method: 'PUT', path, body }));
    await expect(card).toHaveCount(0);
  }
});

test('all four Home media menus share the same layout and first action focus', async ({page}) => {
  await page.addInitScript(()=>localStorage.setItem('test-recent-live','1'));
  await page.goto('/');
  await expect(page.getByRole('link', {name:'Home',exact:true})).toBeVisible();
  await page.evaluate(() => (window as any).a3Test.connectYouTube());
  await page.evaluate(() => (window as any).a3Test.event('youtube'));
  const cases=[
    ['Recently Opened Channels','Authorized test channel', /favourites/,2],
    ['Continue Watching','Authorized test movie', /Mark as watched/,4],
    ['Watch Next','Next test episode', /Mark current episode as watched/,4],
    ['Watch Next','Test YouTube upload', /Mark as watched/,3],
  ] as const;
  for(const [shelf,title,primary,count] of cases){
    const card=page.getByRole('region',{name:shelf,exact:true}).getByRole('button',{name:new RegExp(title)});
    await expect(card).toBeVisible();
    await card.click({button:'right'});
    const dialog=page.getByRole('dialog',{name:title,exact:true});
    await expect(dialog).toHaveClass('media-action-dialog');
    await expect(dialog.locator('footer button')).toHaveCount(count);
    await expect(dialog.getByRole('button',{name:primary})).toBeFocused();
    expect(await dialog.locator('footer').evaluate(footer=>{
      const buttons=Array.from(footer.querySelectorAll('button'),b=>b.getBoundingClientRect());
      return buttons.every((r,i)=>Math.abs(r.left-buttons[0].left)<2 &&
        Math.abs(r.width-buttons[0].width)<2 && (i===0 || r.top>=buttons[i-1].bottom));
    })).toBe(true);
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
  }

  await page.getByRole('region', { name: 'Continue Watching', exact: true }).getByRole('button', { name: /Authorized test movie/ }).click({ button: 'right' });
  await page.getByRole('dialog', { name: 'Authorized test movie', exact: true }).getByRole('button', { name: 'Go to movie', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Authorized test movie', exact: true })).toBeVisible();

  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await page.getByRole('region', { name: 'Watch Next', exact: true }).getByRole('button', { name: /Next test episode/ }).click({ button: 'right' });
  await page.getByRole('dialog', { name: 'Next test episode', exact: true }).getByRole('button', { name: 'Go to episode', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Authorized test series', exact: true })).toBeVisible();
  await expect(page.locator('.episode-rows .episode button').first()).toBeFocused();

  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await page.getByRole('region', { name: 'Watch Next', exact: true }).getByRole('button', { name: /Test YouTube upload/ }).click({ button: 'right' });
  await page.getByRole('dialog', { name: 'Test YouTube upload', exact: true }).getByRole('button', { name: 'Go to video', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'YouTube', exact: true })).toBeVisible();
  await expect(page.locator('.youtube-feed [data-focus-id="youtube:abcdefghijk"]')).toBeFocused();
});

test('jumping to an episode opens the target non-default season and focuses that episode even across async scoped loads', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('test-scoped-jump', '1');
  });
  await page.goto('/');
  const nextCard = page.getByRole('region', { name: 'Watch Next', exact: true }).getByRole('button', { name: /Following test episode/ });
  await expect(nextCard).toBeVisible();
  await nextCard.click({ button: 'right' });
  await page.getByRole('dialog', { name: 'Following test episode', exact: true }).getByRole('button', { name: 'Go to episode', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Authorized test series', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: /Season 1/ })).toHaveAttribute('aria-pressed', 'true');
  const targetEpisode = page.getByRole('button', { name: 'Episode two', exact: true });
  await expect(targetEpisode).toBeFocused();
  await expect(targetEpisode.locator('..')).toHaveClass(/initial-episode/);
  await page.getByRole('button', { name: 'Refresh season', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests
    .filter((r: any) => r.method === 'POST' && r.path === '/api/v1/series' && r.body.force)
    .map((r: any) => [r.body.season, r.body.full]))).toEqual([['season/1', false]]);
});

test('a long channel artwork label stays inside its Home card', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-recent-long', '1'));
  await page.goto('/');
  const title = 'ExtremelyLongChannelNameWithoutAnyWhitespace';
  const channel = page.getByRole('region', { name: 'Recently Opened Channels' }).getByRole('button', { name: title });
  const fallback = channel.locator('.channel-art > span');
  await expect(fallback).toBeVisible();
  await expect(fallback).toHaveCSS('text-overflow', 'ellipsis');
  expect(await fallback.evaluate(element => element.scrollWidth > element.clientWidth)).toBe(true);
});

test('Back from Home playback returns to the exact card, including fullscreen live TV', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-recent-live', '1'));
  await page.goto('/');
  for (const [shelf, title, kind] of [
    ['Recently Opened Channels', 'Authorized test channel', 'live'],
    ['Continue Watching', 'Authorized test movie', 'movie'],
    ['Watch Next', 'Next test episode', 'series'],
  ]) {
    const card = page.getByRole('region', { name: shelf }).getByRole('button', { name: new RegExp(title) });
    await card.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('heading', { name: new RegExp(title) })).toBeVisible();
    await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests)).toContainEqual(
      expect.objectContaining({ method: 'POST', path: '/api/v1/playback', body: expect.objectContaining({ kind }) }),
    );
    await expect(page.locator('.player-overlay')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
    await expect(card).toBeFocused();
  }
});

test('revisiting a cached page avoids duplicate catalog and history reads', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByRole('region', { name: 'Watch Next' }).getByText('Next test episode')).toBeVisible();
  const count = (path: string) => page.evaluate(prefix => (window as any).a3Test.requests.filter(
    (request: any) => request.method === 'GET' && request.path.startsWith(prefix)).length, path);
  const history = await count('/api/v1/history?');
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await expect(page.locator('.poster-grid .card')).toHaveCount(1);
  const catalog = await count('/api/v1/catalog?');
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Watch Next' }).getByText('Next test episode')).toBeVisible();
  expect(await count('/api/v1/history?')).toBe(history);
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await expect(page.locator('.poster-grid .card')).toHaveCount(1);
  expect(await count('/api/v1/catalog?')).toBe(catalog);
  await page.evaluate(() => (window as any).a3Test.event('catalog'));
  await expect.poll(() => count('/api/v1/catalog?')).toBeGreaterThan(catalog);
});

test('profile management creates and switches profiles without another connection', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByRole('region', { name: 'Continue Watching' }).getByText('Authorized test movie')).toBeVisible();
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Profile Management', exact: true }).click();
  await page.getByRole('button', { name: 'Edit Test profile', exact: true }).click();
  const rename = page.getByRole('dialog', { name: 'Edit profile' });
  await rename.getByRole('textbox', { name: 'Profile name' }).fill('Renamed default');
  await rename.getByRole('button', { name: 'Save' }).click();
  await expect(page.locator('.profile-control').getByRole('button', { name: /Renamed default/ })).toBeVisible();
  await page.getByRole('button', { name: '+ Add Profile', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Add profile' });
  await dialog.getByRole('textbox', { name: 'Profile name' }).fill('Family');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await page.locator('.row-main').filter({ hasText: 'Family' }).click();
  await expect(page.locator('.profile-control').getByRole('button', { name: /Family/ })).toBeVisible();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests.some(
    (r: any) => r.profileId === 2 && r.path?.startsWith('/api/v1/history?')))).toBe(true);
  await expect(page.getByRole('region', { name: 'Continue Watching' }).getByText('Authorized test movie')).toHaveCount(0);
  await page.reload();
  await expect(page.locator('.profile-control').getByRole('button', { name: /Family/ })).toBeVisible();
  await page.locator('.profile-control').getByRole('button', { name: /Family/ }).click();
  await page.locator('.profile-popover').getByRole('button', { name: 'Renamed default', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Continue Watching' }).getByText('Authorized test movie')).toBeVisible();
});

test('watched movie and show thumbnails use a bottom-right eye', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-watched-titles', '1'));
  await page.goto('/');
  await page.reload();
  await expect(page.getByText('Next test episode', { exact: true })).toBeVisible();
  for (const [tab, title] of [['Movies', 'Authorized test movie'], ['TV Shows', 'Authorized test series']]) {
    await page.getByRole('link', { name: tab, exact: true }).click();
    const badge = page.locator('.poster-grid').getByRole('button', { name: title, exact: true }).getByRole('img', { name: 'Watched' });
    await expect(badge).toBeVisible();
    await expect(badge).toHaveCSS('bottom', '8px');
    await expect(badge).toHaveCSS('right', '8px');
  }
});

test('Movies and TV Shows favourites request only the requested kind and refresh on demand', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await page.locator('.categories').getByRole('button', { name: 'Favourites', exact: true }).click();
  const requested = (kind: string, force = false) => page.evaluate(({ kind, force }) =>
    (window as any).a3Test.requests.some((r: any) => {
      if (!r.path?.startsWith('/api/v1/favorites?')) return false;
      const q = new URLSearchParams(r.path.split('?')[1]);
      return q.get('kind') === kind && q.get('sync') === 'true' && (!force || q.get('force') === 'true');
    }), { kind, force });
  await expect.poll(() => requested('movie')).toBe(true);
  await page.getByRole('button', { name: 'Refresh favourites' }).click();
  await expect.poll(() => requested('movie', true)).toBe(true);
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.locator('.categories').getByRole('button', { name: 'Favourites', exact: true }).click();
  await expect.poll(() => requested('series')).toBe(true);
});

test('series navigation separates actions from seasons and episodes', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  const edit = page.getByRole('button', { name: 'Edit categories' });
  const firstCategory = page.locator('.categories > button').first();
  await firstCategory.focus();
  await page.keyboard.press('ArrowUp');
  await expect(edit).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(edit).toBeFocused();
  await edit.focus();
  await page.keyboard.press('ArrowDown');
  await expect(firstCategory).toBeFocused();
  const show = page.getByRole('button', { name: 'Authorized test series', exact: true });
  const blue = () => page.evaluate(() => window.mediaHubRemoteKey?.('ColorF3Blue'));
  const info = page.locator('dialog.title-info');
  await show.focus();
  await blue();
  await expect(info).toHaveAccessibleName('Authorized test series');
  await page.keyboard.press('Escape');
  await expect(show).toBeFocused();
  await show.click();
  const play = page.getByRole('button', { name: 'Resume Real episode', exact: true });
  await expect(play).toBeFocused();
  await blue();
  await expect(info).toHaveAccessibleName('Authorized test series');
  await page.keyboard.press('Escape');
  await expect(play).toBeFocused();
  const refresh = page.getByRole('button', { name: 'Refresh episodes', exact: true });
  const seriesWatched = page.getByRole('button', { name: 'Mark series watched', exact: true });
  const season = page.getByRole('button', { name: 'Season 1 1 episode', exact: true });
  const episode = page.getByRole('button', { name: 'Real episode', exact: true });
  await expect(page.getByRole('button', { name: 'Download series', exact: true })).toBeEnabled();
  await expect(seriesWatched).toBeEnabled();
  await episode.focus();
  await blue();
  await expect(info).toHaveAccessibleName('Authorized test series');
  await page.keyboard.press('Escape');
  await expect(episode).toBeFocused();
  expect(await episode.evaluate(button => getComputedStyle(button, '::before').content)).toBe('none');
  const watched = page.getByRole('button', { name: 'Mark Real episode watched' });
  expect(await watched.evaluate(button => getComputedStyle(button, '::before').backgroundColor)).toBe('rgb(102, 187, 106)');

  const order = page.getByRole('button', { name: 'Oldest first', exact: true });
  await order.click();
  await expect(episode).toBeFocused();
  await expect(page.getByRole('button', { name: 'Newest first', exact: true })).toHaveAttribute('aria-pressed', 'false');
  await page.getByRole('button', { name: 'Newest first', exact: true }).click();
  await play.focus();
  for (const name of ['Add Authorized test series to favourites', 'Download series', 'Mark series watched']) {
    await page.keyboard.press('ArrowRight');
    await expect(page.getByRole('button', { name, exact: true })).toBeFocused();
  }
  await page.keyboard.press('ArrowRight');
  const watchNext = page.getByRole('button', {name:'Remove from Watch Next',exact:true});
  await expect(watchNext).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(watchNext).toBeFocused();
  await season.focus();
  await page.keyboard.press('ArrowUp');
  await expect(refresh).toBeFocused();
  await season.focus();
  await page.keyboard.press('ArrowRight');
  await expect(episode).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('button', { name: 'Mark Real episode watched', exact: true })).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('button', { name: 'Download Real episode', exact: true })).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(page.getByRole('button', { name: 'Mark Real episode watched', exact: true })).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(episode).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(season).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(episode).toBeFocused();
  const seasonWatched = page.getByRole('button', { name: 'Mark season watched', exact: true });
  const seasonDownload = page.getByRole('button', { name: 'Download season', exact: true });
  const back = page.getByRole('button', { name: 'Back', exact: true });
  await page.keyboard.press('ArrowUp');
  await expect(seasonWatched).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(seasonDownload).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(order).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(order).toBeFocused();
  await page.keyboard.press('ArrowUp');
  const moreInfo = page.locator('.detail-hero .synopsis-toggle');
  if (await moreInfo.count()) {
    await expect(moreInfo).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(moreInfo).toHaveText('Show less');
    await page.keyboard.press('ArrowUp');
  }
  await expect(play).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(back).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(back).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(play).toBeFocused();
  await page.keyboard.press('ArrowDown');
  if (await moreInfo.count()) {
    await expect(moreInfo).toBeFocused();
    await page.keyboard.press('ArrowDown');
  }
  await expect(order).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(episode).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(episode).toBeFocused();
});

test('catalog sort and pinning are remote-friendly and scoped to server queries', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  const pin = page.getByRole('button', { name: 'Pin favourites' });
  await expect(pin).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'Sort: Alphabetical (A–Z)' }).click();
  await expect(page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Alphabetical (A–Z)' })).toBeFocused();
  await page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Reverse alphabetical (Z–A)' }).click();
  await pin.focus();
  await page.keyboard.press('Enter');
  await expect(pin).toHaveAttribute('aria-pressed', 'false');
  const requested = (path: string, sort: string, pin?: string) => page.evaluate(({ path, sort, pin }) =>
    (window as any).a3Test.requests.some((r: any) => {
      if (!r.path?.startsWith('/api/v1/' + path + '?')) return false;
      const q = new URLSearchParams(r.path.split('?')[1]);
      return q.get('kind') === 'movie' && q.get('sort') === sort && q.get('offset') === '0'
        && (pin === undefined || q.get('pin_favorites') === pin);
    }), { path, sort, pin });
  await expect.poll(() => requested('catalog','name_desc','false')).toBe(true);
  await page.locator('.categories').getByRole('button', { name: 'Favourites', exact: true }).click();
  await expect(pin).toBeDisabled();
  await page.getByRole('button', { name: 'Sort: Reverse alphabetical (Z–A)' }).click();
  await expect(page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Reverse alphabetical (Z–A)' })).toBeFocused();
  await page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Last update (newest first)' }).click();
  await expect.poll(() => requested('favorites','updated')).toBe(true);
});

test('Live TV sorting and pinning sit in the header with channel-number options', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  const toolbar = page.locator('.heading .tools');
  await expect(toolbar.getByRole('button', { name: 'Pin favourites' })).toHaveAttribute('aria-pressed', 'true');
  await expect(toolbar.getByRole('button', { name: 'Refresh categories' })).toBeVisible();
  await expect(toolbar.getByRole('button', { name: 'List view' })).toBeVisible();
  await toolbar.getByRole('button', { name: 'Sort: Recently played' }).click();
  const dialog = page.getByRole('dialog', { name: 'Sort titles' });
  await expect(dialog.getByRole('button', { name: 'Last update (newest first)' })).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Channel number (ascending)' }).click();
  const requested = (sort: string) => page.evaluate(sort =>
    (window as any).a3Test.requests.some((r: any) => {
      if (!r.path?.startsWith('/api/v1/catalog?')) return false;
      const q = new URLSearchParams(r.path.split('?')[1]);
      return q.get('kind') === 'live' && q.get('sort') === sort;
    }), sort);
  await expect.poll(() => requested('channel_number')).toBe(true);
  await toolbar.getByRole('button', { name: 'Sort: Channel number (ascending)' }).click();
  await dialog.getByRole('button', { name: 'Channel number (descending)' }).click();
  await expect.poll(() => requested('channel_number_desc')).toBe(true);
  await toolbar.getByRole('button', { name: 'Sort: Channel number (descending)' }).click();
  await dialog.getByRole('button', { name: 'Recently played' }).click();
  await expect.poll(() => requested('recent_channel_number_desc')).toBe(true);
});

test('YouTube sorts played channels first and keeps the fallback for untouched channels', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.connectYouTube());
  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  const channels = page.locator('[data-focus-id^="subscription:"] strong');
  await expect(channels).toHaveText(['Unknown count channel', 'Empty channel', 'Test YouTube channel']);
  await page.getByRole('button', { name: 'Sort: Recently played' }).click();
  await page.getByRole('button', { name: 'Reverse alphabetical (Z–A)' }).click();
  await page.getByRole('button', { name: 'Sort: Reverse alphabetical (Z–A)' }).click();
  await page.getByRole('button', { name: 'Recently played', exact: true }).click();
  await expect(channels).toHaveText(['Unknown count channel', 'Test YouTube channel', 'Empty channel']);
});

test('TV Shows remembers Last update under Recently played after reload', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.getByRole('button', { name: 'Sort: Recently played' }).click();
  await page.getByRole('button', { name: 'Last update (newest first)' }).click();
  await page.getByRole('button', { name: 'Sort: Last update (newest first)' }).click();
  await page.getByRole('button', { name: 'Recently played', exact: true }).click();
  await page.reload();
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests.some((r: any) =>
    r.path?.startsWith('/api/v1/catalog?kind=series') && r.path.includes('sort=recent_updated')))).toBe(true);
});

test('Live TV, Movies, TV Shows, and YouTube remember view, sort, and pin per screen across reload', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.connectYouTube());

  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  await page.getByRole('button', { name: 'List view', exact: true }).click();
  await page.getByRole('button', { name: 'Sort: Recently played' }).click();
  await page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Channel number (ascending)' }).click();
  await page.getByRole('button', { name: 'Pin favourites' }).click();

  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Grid view', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: 'Sort: Alphabetical (A–Z)' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Pin favourites' })).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'List view', exact: true }).click();
  await page.getByRole('button', { name: 'Sort: Alphabetical (A–Z)' }).click();
  await page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Last update (newest first)' }).click();
  await page.getByRole('button', { name: 'Pin favourites' }).click();

  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Grid view', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: 'Pin favourites' })).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'Sort: Recently played' }).click();
  await page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Reverse alphabetical (Z–A)' }).click();

  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Grid view', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: 'Pin favourites' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: 'Unwatched only', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'List view', exact: true }).click();
  await page.getByRole('button', { name: 'Test YouTube channel', exact: true }).click();
  await page.getByRole('button', { name: 'Sort: Recently played' }).click();
  await page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Last update (newest first)' }).click();
  await expect(page.getByRole('button', { name: 'Pin favourites' })).toHaveCount(0);

  await page.reload();
  await page.evaluate(() => (window as any).a3Test.connectYouTube());

  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  await expect(page.getByRole('button', { name: 'List view', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: 'Sort: Channel number (ascending)' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Pin favourites' })).toHaveAttribute('aria-pressed', 'false');

  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await expect(page.getByRole('button', { name: 'List view', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: 'Sort: Last update (newest first)' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Pin favourites' })).toHaveAttribute('aria-pressed', 'false');

  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Grid view', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: 'Sort: Reverse alphabetical (Z–A)' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Pin favourites' })).toHaveAttribute('aria-pressed', 'true');

  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  await expect(page.getByRole('button', { name: 'List view', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'Test YouTube channel', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Sort: Last update (newest first)' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Pin favourites' })).toHaveCount(0);
});

test('scoped server events suppress redundant reloads and preserve focus on Live TV and YouTube', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.connectYouTube());
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  const channel = page.getByRole('button', { name: 'Authorized test channel', exact: true });
  await expect(channel).toBeVisible();
  const loads = () => page.evaluate(() => ((window as any).a3Test.commands as PlayerCommand[]).filter(c => c.type === 'load'));
  await expect.poll(async () => (await loads()).length).toBe(1);
  await page.evaluate(generation => (window as any).a3Test.emit(generation, {}), (await loads())[0].generation);
  await expect(page.getByText('Real program')).toBeVisible();
  await channel.focus();

  const liveCounts = () => page.evaluate(() => {
    const reqs = (window as any).a3Test.requests as { path?: string }[];
    return {
      catalog: reqs.filter(r => r.path?.startsWith('/api/v1/catalog?kind=live')).length,
      categories: reqs.filter(r => r.path?.startsWith('/api/v1/categories?kind=live')).length,
      epg: reqs.filter(r => r.path?.startsWith('/api/v1/epg?')).length,
    };
  });
  const beforeLive = await liveCounts();
  await page.evaluate(() => {
    (window as any).a3Test.event('watch');
    (window as any).a3Test.event('youtube');
    (window as any).a3Test.event('transfers');
  });
  await page.waitForTimeout(350);
  expect(await liveCounts()).toEqual(beforeLive);
  expect(await loads()).toHaveLength(1);
  await expect(channel).toBeFocused();
  await expect(page.getByText('Loading…')).toHaveCount(0);

  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  const video = page.getByRole('button', { name: /Test YouTube upload/ }).first();
  await expect(video).toBeVisible();
  await video.focus();
  const ytCounts = () => page.evaluate(() => {
    const reqs = (window as any).a3Test.requests as { path?: string }[];
    return {
      subs: reqs.filter(r => r.path?.startsWith('/api/v1/youtube/subscriptions')).length,
      videos: reqs.filter(r => r.path?.startsWith('/api/v1/youtube/videos')).length,
    };
  });
  const beforeYt = await ytCounts();
  await page.evaluate(() => {
    (window as any).a3Test.event('watch');
    (window as any).a3Test.event('catalog');
  });
  await page.waitForTimeout(350);
  expect(await ytCounts()).toEqual(beforeYt);
  await expect(video).toBeFocused();

  await page.evaluate(() => (window as any).a3Test.event('youtube'));
  await expect.poll(async () => (await ytCounts()).videos).toBeGreaterThan(beforeYt.videos);
  await expect(video).toBeFocused();
  await expect(page.getByText('Loading videos…')).toHaveCount(0);
});

test('server browse toolbar stays on one action row at TV widths', async ({ page }) => {
  await page.goto('/');
  for (const width of [1920,1280,960]) {
    await page.setViewportSize({ width, height: Math.round(width * 9 / 16) });
    for (const section of ['Movies','TV Shows','Live TV']) {
      await page.getByRole('link', { name: section, exact: true }).click();
      const group = page.locator('.heading .tools').getByRole('group', { name: 'Browse actions' });
      await expect(group.getByRole('button', { name: /Sort:/ })).toBeVisible();
      await expect(group.getByRole('button', { name: 'Pin favourites' })).toBeVisible();
      const geometry = await group.evaluate(node => {
        const controls = [...node.querySelectorAll(':scope > button, :scope > label')].map(el => el.getBoundingClientRect());
        const header = node.closest('.heading')!.getBoundingClientRect();
        const centers = controls.map(r => r.top + r.height / 2);
        return { count: controls.length, rowSpread: Math.max(...centers) - Math.min(...centers),
          contained: controls.every(r => r.left >= header.left - 1 && r.right <= header.right + 1 && r.bottom <= header.bottom + 1) };
      });
      expect(geometry.count).toBe(6);
      expect(geometry.rowSpread).toBeLessThanOrEqual(2);
      expect(geometry.contained).toBe(true);
      const search = page.locator('.heading .tools').getByRole('searchbox');
      await expect(search).toHaveCount(0);
      const searchButton = group.getByRole('button', { name: /^Filter / });
      await searchButton.click();
      await expect(search).toBeFocused();
      expect(await search.evaluate(el => {
        const tools = el.closest('.tools')!;
        const group = tools.querySelector('.browse-actions')!.getBoundingClientRect();
        const rect = el.closest('.filter')!.getBoundingClientRect();
        const bounds = tools.getBoundingClientRect();
        return Math.abs(rect.right - bounds.right) <= 2 &&
          ((rect.left >= group.right - 2 && rect.left - group.right <= 10) ||
            (rect.top >= group.bottom - 2 && Math.abs(group.right - bounds.right) <= 2));
      })).toBe(true);
      await search.press('Escape');
      await expect(searchButton).toBeFocused();
    }
  }
});

test('YouTube device sign-in and successful external handoff only mark launched videos', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  await page.getByRole('button', { name: 'YouTube Settings' }).click();
  await expect(page.getByText('No account connected')).toBeVisible();
  await page.evaluate(() => {
    (window as any).a3Test.requireYouTubeReauthorization();
    window.dispatchEvent(new Event('focus'));
  });
  await expect(page.getByText('Google authorization needs to be renewed. Connect Google again.')).toBeVisible();
  await page.getByRole('button', { name: 'Connect Google' }).click();
  await expect(page.getByText('ABCD-EFGH', { exact: true })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Google device authorization' }).getByText('www.google.com/device', { exact: true })).toBeVisible();
  await page.evaluate(() => (window as any).a3Test.connectYouTube());
  await page.getByRole('button', { name: 'Check connection' }).click();
  await expect(page.getByRole('button', { name: 'Disconnect', exact: true })).toBeVisible();
  await expect(page.getByText('Reconnect required')).toHaveCount(0);
  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  const video = page.getByRole('button', { name: /Test YouTube upload/ }).first();
  await video.click({ button: 'right' });
  const dialog = page.getByRole('dialog', { name: 'Test YouTube upload' });
  await expect(dialog.getByRole('button', { name: 'Add to favourites', exact: true })).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Add to Watch Next' }).click();
  await expect(dialog.getByRole('button', { name: 'Remove from Watch Next' })).toBeVisible();
  await page.evaluate(() => (window as any).a3Test.failYouTube(true));
  await dialog.getByRole('button', { name: 'Play on YouTube' }).click();
  await expect(dialog.getByRole('alert')).toContainText('No compatible YouTube app');
  await expect(dialog.getByRole('button', { name: 'Mark as watched' })).toBeVisible();
  await page.evaluate(() => (window as any).a3Test.failYouTube(false));
  await dialog.getByRole('button', { name: 'Close', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await video.click();
  await expect(page.locator('.youtube-feed .card-link').first().getByRole('img', { name: 'Watched' })).toBeVisible();
  await page.getByRole('button', { name: 'Unwatched only', exact: true }).click();
  await expect(page.getByText('No videos found')).toBeVisible();
  const requests = await page.evaluate(() => (window as any).a3Test.requests);
  const launches = requests.filter((r: any) => r.path === '/api/v1/youtube/watched');
  expect(launches).toHaveLength(1);
  expect(launches[0].body).toMatchObject({ launched: true, channel: 'UC1234567890123456789012' });
  expect(requests).toContainEqual(expect.objectContaining({ type: 'openExternal', url: 'https://www.youtube.com/watch?v=abcdefghijk' }));
  await page.getByRole('button', { name: 'Test YouTube channel', exact: true }).click();
  await video.click({ button: 'right' });
  await dialog.getByRole('button', { name: 'Mark as unwatched' }).click();
  await expect(dialog.getByRole('button', { name: 'Mark as watched' })).toBeVisible();
});

test('YouTube subscription opt-in adds the upload to Home', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByRole('link', {name:'Home',exact:true})).toBeVisible();
  await page.evaluate(() => (window as any).a3Test.connectYouTube(false));
  await page.evaluate(() => (window as any).a3Test.event('youtube'));
  const next = page.getByRole('region', { name: 'Watch Next' });
  await expect(next.getByRole('button', { name: /Test YouTube upload/ })).toHaveCount(0);
  await page.getByRole('link', {name:'YouTube',exact:true}).click();
  await page.getByRole('button', {name:'Test YouTube channel',exact:true}).click();
  await page.getByRole('button', {name:'Add to Watch Next',exact:true}).click();
  await expect(page.getByRole('button', {name:'Remove from Watch Next',exact:true})).toBeFocused();
  await page.getByRole('link', {name:'Home',exact:true}).click();
  await expect(next.getByRole('button', { name: /Test YouTube upload/ })).toBeVisible();
  const card = next.getByRole('button', { name: /Test YouTube upload/ });
  await card.focus();
  await page.keyboard.down('Enter');
  const menu = page.getByRole('dialog', { name: 'Test YouTube upload' });
  await expect(menu).toBeVisible();
  await page.keyboard.up('Enter');
  await menu.getByRole('button', { name: 'Close', exact: true }).click();
  await card.click({button:'right'});
  await expect(menu).toBeVisible();
  await expect(menu.getByRole('button', { name: 'Remove from Watch Next' })).toBeVisible();
  const dialog = page.getByRole('dialog', { name: 'Test YouTube upload' });
  await expect(dialog.getByText('Test YouTube channel · YouTube · Watch Next', {exact:true})).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Mark as watched' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Go to video', exact: true })).toBeVisible();
  await expect(dialog.locator('footer button')).toHaveCount(3);
  await dialog.getByRole('button', { name: 'Close', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await card.click();
  await expect(next.getByRole('button', { name: /Test YouTube upload/ })).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests)).toContainEqual(
    expect.objectContaining({ type: 'openExternal', url: 'https://www.youtube.com/watch?v=abcdefghijk' }));
});

test('YouTube feed refresh keeps the active revision key when a server event lands during watched update', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.connectYouTube());
  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  await page.getByRole('button', { name: /Test YouTube upload/ }).first().click({ button: 'right' });
  const dialog = page.getByRole('dialog', { name: 'Test YouTube upload' });
  await page.evaluate(() => (window as any).a3Test.holdWatched());
  await dialog.getByRole('button', { name: 'Play on YouTube' }).click();
  await page.waitForTimeout(50);
  await page.evaluate(() => (window as any).a3Test.event('catalog'));
  await page.waitForTimeout(350);
  await page.evaluate(() => (window as any).a3Test.releaseWatched());
  await expect(dialog).toHaveCount(0);
  await expect(page.locator('.youtube-feed .card-link').first().getByRole('img', { name: 'Watched' })).toBeVisible();
  await page.getByRole('button', { name: 'Unwatched only', exact: true }).click();
  await expect(page.getByText('No videos found')).toBeVisible();
});

test('settings tabs transfer focus to the active panel and back', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  for (const [tabName, controlName] of [['Portal Management', '+ Add Portal'], ['YouTube', 'Connect Google']]) {
    const tab = page.locator('.settings-nav').getByRole('button', { name: tabName, exact: true });
    await tab.click();
    const control = page.locator('.settings-main').getByRole('button', { name: controlName, exact: true });
    await expect(control).toBeEnabled();
    await tab.focus();
    await page.keyboard.press('ArrowRight');
    await expect(control).toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await expect(tab).toBeFocused();
  }
  await page.locator('.settings-nav').getByRole('button', { name: 'Portal Management', exact: true }).click();
  await expect(page.locator('.portal-list .panel.portal')).toHaveCount(1);
  await expect(page.locator('.portal-credentials .panel.portal')).toHaveCount(2);
  await page.getByRole('button', { name: '+ Add Portal', exact: true }).click();
  const addPortal = page.getByRole('dialog', { name: 'Add portal', exact: true });
  await expect(addPortal).toHaveClass(/portal-editor/);
  await addPortal.getByLabel('Name', { exact: true }).fill('Backup portal');
  await addPortal.getByLabel('Portal URL', { exact: true }).fill('https://backup.example/stalker_portal');
  await addPortal.getByLabel('MAC address', { exact: true }).fill('02:00:00:00:00:99');
  await addPortal.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(addPortal).toHaveCount(0);
  await expect(page.locator('.portal-list .panel.portal')).toHaveCount(2);
  await page.getByRole('button', { name: 'Actions for Backup portal', exact: true }).click();
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(page.locator('.portal-list .panel.portal').filter({ hasText: 'Backup portal' }).getByText('● Connected')).toBeVisible();
  const library = page.locator('.settings-nav').getByRole('button', { name: 'Local Library', exact: true });
  await expect(library).toBeDisabled();
  await expect(page.getByRole('heading', { name: 'Local Library', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: '+ Add Folder', exact: true })).toHaveCount(0);
});

test('Local Library settings lists permitted roots and lets managers scan', async ({page}) => {
  await page.addInitScript(()=>localStorage.setItem('test-local-library','manage'));
  await page.goto('/');
  await page.getByRole('link',{name:'Settings',exact:true}).click();
  const tab=page.locator('.settings-nav').getByRole('button',{name:'Local Library',exact:true});
  await expect(tab).toBeEnabled();await tab.click();
  await expect(page.getByRole('heading',{name:'Family films',exact:true})).toBeVisible();
  await page.getByRole('button',{name:'Scan',exact:true}).click();
  await expect(page.getByRole('status')).toContainText('Scan ');
  await expect.poll(()=>page.evaluate(()=>(window as any).a3Test.requests)).toContainEqual(expect.objectContaining({method:'POST',path:'/api/v1/local-library/roots/films/scan'}));
});

test('profile menu opens on current profile and Down selects the next profile', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Profile Management', exact: true }).click();
  await page.getByRole('button', { name: '+ Add Profile', exact: true }).click();
  const editor = page.getByRole('dialog', { name: 'Add profile' });
  await editor.getByRole('textbox', { name: 'Profile name', exact: true }).fill('Family');
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('Family', { exact: true })).toBeVisible();
  const toggle = page.locator('.profile-control > button');
  await expect(toggle).toContainText('Test profile');
  await toggle.focus();
  await page.keyboard.press('Enter');
  const menu = page.locator('.profile-popover');
  await expect(menu.getByRole('button', { name: 'Test profile', exact: true })).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(menu.getByRole('button', { name: 'Family', exact: true })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(toggle).toBeFocused();
});

test('Favourites has one profile-owned list and no collection navigation', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Favourites', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Favourites', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Collections', exact: true })).toHaveCount(0);
});

test('settings navigation keeps strict menu, sidebar, card, and modal ordering', async ({ page }) => {
  await page.goto('/');
  const settingsLink = page.getByRole('link', { name: 'Settings', exact: true });
  await settingsLink.click();
  const portalTab = page.locator('.settings-nav').getByRole('button', { name: 'Portal Management', exact: true });
  const profileTab = page.locator('.settings-nav').getByRole('button', { name: 'Profile Management', exact: true });
  const addPortal = page.getByRole('button', { name: '+ Add Portal', exact: true });
  const editPortal = page.getByRole('button', { name: 'Edit Test portal', exact: true });
  const portalActions = page.getByRole('button', { name: 'Actions for Test portal', exact: true });
  const setPassword = page.getByRole('button', { name: 'Set password', exact: true });
  const resetPin = page.getByRole('button', { name: 'Reset PIN', exact: true });

  await portalTab.focus();
  await page.keyboard.press('ArrowLeft');
  await expect(settingsLink).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(portalTab).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(profileTab).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(portalTab).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(portalTab).toBeFocused();

  await page.keyboard.press('ArrowRight');
  await expect(addPortal).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(addPortal).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(editPortal).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(portalActions).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(portalActions).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(editPortal).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(setPassword).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(resetPin).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(resetPin).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(portalTab).toBeFocused();
});

test('token connection can set and reset its password in Settings', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  const set = page.getByRole('button', { name: 'Set password', exact: true });
  await set.click();
  const dialog = page.getByRole('dialog', { name: 'Set password', exact: true });
  await dialog.getByLabel('Client token', { exact: true }).fill('test-client-token');
  await dialog.getByLabel('New password', { exact: true }).fill('initial-test-password');
  await dialog.getByLabel('Confirm password', { exact: true }).fill('different-password');
  await expect(dialog.getByRole('button', { name: 'Save password' })).toBeDisabled();
  await dialog.getByLabel('Confirm password', { exact: true }).fill('initial-test-password');
  await dialog.getByRole('button', { name: 'Save password' }).click();
  await expect(page.getByText('Password saved. Existing password sessions have been signed out.')).toBeVisible();
  await page.getByRole('button', { name: 'Reset password', exact: true }).click();
  const reset = page.getByRole('dialog', { name: 'Reset password', exact: true });
  await expect(reset.locator('form.editor')).toBeVisible();
  const clientToken = reset.getByLabel('Client token', { exact: true });
  const newPassword = reset.getByLabel('New password', { exact: true });
  const confirmPassword = reset.getByLabel('Confirm password', { exact: true });
  await expect(clientToken).toBeVisible();
  await expect(newPassword).toBeVisible();
  await expect(confirmPassword).toBeVisible();
  const first = (await newPassword.boundingBox())!;
  const second = (await confirmPassword.boundingBox())!;
  expect(first.width).toBeGreaterThan(240);
  expect(first.height).toBeGreaterThanOrEqual(48);
  expect(Math.abs(first.x - second.x)).toBeLessThan(2);
  expect(Math.abs(first.width - second.width)).toBeLessThan(2);
  expect(second.y).toBeGreaterThan(first.y + first.height);
  await reset.getByRole('button', { name: 'Close', exact: true }).focus();
  await page.keyboard.press('ArrowDown');
  await expect(clientToken).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(newPassword).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(confirmPassword).toBeFocused();
  await clientToken.fill('wrong-token');
  await newPassword.fill('replacement-test-password');
  await confirmPassword.fill('replacement-test-password');
  await reset.getByRole('button', { name: 'Save password' }).click();
  await expect(reset.getByRole('alert')).toHaveText('Invalid client token');
  await clientToken.fill('test-client-token');
  await reset.getByRole('button', { name: 'Save password' }).click();
  await expect(reset).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests.filter(
    (r: any) => r.path === '/api/v1/password' && r.method === 'PUT').length)).toBe(3);
});

test('Google device authorization renders a large square QR code and readable code', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.locator('.settings-nav').getByRole('button', { name: 'YouTube', exact: true }).click();
  await page.getByRole('button', { name: 'Connect Google', exact: true }).click();
  const section = page.getByRole('region', { name: 'Google device authorization' });
  const qr = section.locator('.youtube-auth-qr > svg');
  await expect(qr).toBeVisible();
  await expect(section.getByText('ABCD-EFGH', { exact: true })).toBeVisible();
  await expect(section.getByText('www.google.com/device', { exact: true })).toBeVisible();
  for (const viewport of [{ width: 1440, height: 810 }, { width: 390, height: 844 }]) {
    await page.setViewportSize(viewport);
    const bounds = (await qr.boundingBox())!;
    expect(bounds.width).toBeGreaterThanOrEqual(180);
    expect(Math.abs(bounds.width - bounds.height)).toBeLessThan(2);
    const card = (await section.boundingBox())!;
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(card.x + card.width + 1);
  }
});


test('global PIN settings are separate from profile unlock and use aligned credential fields', async ({page}) => {
  await page.goto('/');
  await page.getByRole('link', {name:'Settings', exact:true}).click();
  await page.getByRole('button',{name:'Reset PIN',exact:true}).click();
  const pin = page.getByRole('dialog',{name:'Reset PIN'});
  await expect(pin.locator('form.editor')).toBeVisible();
  const tokenInput = pin.getByLabel('Client token',{exact:true});
  await expect(tokenInput).toBeVisible();
  await tokenInput.fill('test-client-token');
  const next = pin.getByLabel('New PIN',{exact:true});
  const confirm = pin.getByLabel('Confirm PIN',{exact:true});
  await next.fill('1234'); await confirm.fill('4321');
  await expect(pin.getByRole('button',{name:'Save PIN'})).toBeDisabled();
  const first=(await next.boundingBox())!, second=(await confirm.boundingBox())!;
  expect(Math.abs(first.x-second.x)).toBeLessThan(2);
  expect(second.y).toBeGreaterThan(first.y+first.height);
  await confirm.fill('1234');
  await pin.getByRole('button',{name:'Save PIN'}).click();
  await expect(pin).toHaveCount(0);
  await expect(page.getByRole('button',{name:'Change PIN',exact:true})).toHaveCount(0);
  await expect(page.getByRole('button',{name:'Reset PIN',exact:true})).toBeVisible();
  await page.locator('.settings-nav').getByRole('button',{name:'Profile Management',exact:true}).click();
  await expect(page.getByRole('button',{name:'Unlock adult channels',exact:true})).toHaveCount(0);
  await page.getByRole('button',{name:'Edit Test profile',exact:true}).click();
  const editProfile=page.getByRole('dialog',{name:'Edit profile',exact:true});
  await expect(editProfile.locator('form.editor')).toBeVisible();
  await editProfile.getByLabel('Enable adult channels',{exact:true}).check();
  await editProfile.getByLabel('Parental PIN',{exact:true}).fill('1234');
  await editProfile.getByRole('button',{name:'Save',exact:true}).click();
  await expect(editProfile).toHaveCount(0);
  await page.getByRole('button',{name:'Edit Test profile',exact:true}).click();
  await expect(editProfile.getByLabel('Enable adult channels',{exact:true})).toBeChecked();
  await editProfile.getByLabel('Enable adult channels',{exact:true}).uncheck();
  await editProfile.getByRole('button',{name:'Save',exact:true}).click();
  await expect(editProfile).toHaveCount(0);
  await page.getByRole('button',{name:'+ Add Profile',exact:true}).click();
  await page.getByLabel('Profile name',{exact:true}).fill('Guest');
  await page.getByRole('button',{name:'Save',exact:true}).click();
  await page.getByRole('button',{name:'Edit Test profile',exact:true}).click();
  await editProfile.getByLabel('Enable adult channels',{exact:true}).check();
  await editProfile.getByLabel('Parental PIN',{exact:true}).fill('1234');
  await editProfile.getByRole('button',{name:'Save',exact:true}).click();
  await page.getByRole('button',{name:'Edit Guest',exact:true}).click();
  await expect(editProfile.getByLabel('Enable adult channels',{exact:true})).not.toBeChecked();
  await editProfile.getByLabel('Enable adult channels',{exact:true}).check();
  await editProfile.getByLabel('Parental PIN',{exact:true}).fill('1234');
  await editProfile.getByRole('button',{name:'Save',exact:true}).click();
  await expect(editProfile).toHaveCount(0);
  await expect.poll(()=>page.evaluate(()=> (window as any).a3Test.requests.some((r:any)=>r.profileId===2&&r.path==='/api/v1/parental/unlock'&&r.method==='POST'))).toBe(true);
});


test('YouTube context menus scope subscription and start-from actions to individual channels', async ({page}) => {
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.connectYouTube());
  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  const subs = page.locator('.youtube-subscriptions');
  const menu = page.getByRole('dialog');
  const channel = subs.getByRole('button', { name: 'Test YouTube channel', exact: true });
  const start = menu.getByRole('button', { name: 'Watch from this video', exact: true });
  await channel.click({ button: 'right' });
  await expect(menu.getByRole('button', { name: 'Mark latest watched' })).toBeEnabled();
  await expect(menu.getByRole('button', { name: 'Remove from Watch Next' })).toBeEnabled();
  await menu.getByRole('button', { name: 'Add channel to favourites' }).click();
  await expect(menu).toHaveCount(0);
  for (const name of ['Favourites', 'All subscriptions']) {
    const aggregate = subs.getByRole('button', { name, exact: true });
    await aggregate.click();
    await aggregate.click({ button: 'right' });
    await expect(menu).toHaveCount(0);
    await page.locator('.youtube-feed .card-link').first().click({ button: 'right' });
    await expect(menu).toBeVisible();
    await expect(start).toHaveCount(0);
    await page.keyboard.press('Escape');
  }
  await channel.click();
  await channel.focus();
  await page.keyboard.down('Enter');
  await expect(menu).toBeVisible();
  await page.keyboard.up('Enter');
  await menu.getByRole('button', { name: 'Remove from Watch Next' }).click();
  await expect(menu).toHaveCount(0);
  await page.locator('.youtube-feed').getByRole('button', { name: 'Older upload' }).click({ button: 'right' });
  await start.click();
  await expect(menu).toHaveCount(0);
  await expect(page.locator('.youtube-channel-actions').getByRole('button', { name: 'Remove from Watch Next' })).toBeEnabled();
  await page.getByRole('button', { name: 'List view', exact: true }).click();
  await page.locator('.youtube-feed .row-main').first().click({ button: 'right' });
  await expect(start).toBeVisible();
  await page.keyboard.press('Escape');
  await subs.getByRole('button', { name: 'Empty channel', exact: true }).click({ button: 'right' });
  await expect(menu.getByRole('button', { name: 'Mark latest watched' })).toBeDisabled();
  await expect(channel).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.press('Escape');
  const requests = await page.evaluate(() => (window as any).a3Test.requests);
  expect(requests.filter((r:any) => r.path === '/api/v1/youtube/watch-next').map((r:any) => r.body)).toEqual([
    { id: 'UC1234567890123456789012', action: 'hide' },
    { id: 'UC1234567890123456789012', action: 'startfrom', video: 'olderupload' },
  ]);
});

test('YouTube uses category-style subscriptions and inline channel icons', async ({page}) => {
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.connectYouTube());
  await page.getByRole('link',{name:'YouTube',exact:true}).click();
  const subs=page.getByRole('complementary',{name:'Subscriptions',exact:true});
  await expect(subs).toHaveClass(/categories/);
  const all=subs.getByRole('button',{name:'All subscriptions',exact:true});
  await expect(all).toHaveAttribute('aria-pressed','true');
  await expect(all.locator('.subscription-count')).toHaveText('3');
  await expect(subs.getByRole('button',{name:'Subscriptions',exact:true})).toBeVisible();
  await expect(subs.locator('.subscription-row')).toHaveCount(0);
  await expect(subs.getByRole('button',{name:/favourites/})).toHaveCount(0);
  const channel=subs.getByRole('button',{name:'Test YouTube channel',exact:true});
  await expect(channel.locator('.subscription-count')).toHaveText((1234).toLocaleString());
  await expect(subs.getByRole('button',{name:'Empty channel',exact:true}).locator('.subscription-count')).toHaveText('0');
  await expect(subs.getByRole('button',{name:'Unknown count channel',exact:true}).locator('.subscription-count')).toHaveText('—');
  await channel.click();
  await expect(page.locator('.youtube-feed-label h3')).toContainText('('+ (1234).toLocaleString()+')');
  await expect(channel).toHaveAttribute('aria-pressed','true');
  await page.getByRole('button',{name:'Search videos',exact:true}).click();
  await expect(page.getByRole('searchbox',{name:'Search videos',exact:true})).toBeFocused();
  await page.getByRole('button',{name:'Close search',exact:true}).click();
  await expect(page.getByRole('button',{name:'Remove from Watch Next',exact:true})).toHaveAttribute('aria-pressed','true');
  const actions=page.getByRole('group',{name:'Channel actions',exact:true});
  await expect(actions.locator('svg').first()).toHaveCSS('color', 'rgb(239, 68, 68)');
  const firstVideo=page.locator('.youtube-feed .card-link').first();
  await expect(firstVideo).toBeVisible();
  await channel.focus();
  await page.keyboard.press('ArrowRight');
  await expect(firstVideo).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(actions.getByRole('button',{name:'Add channel to favourites'})).toBeFocused();
  await expect(actions.getByRole('button',{name:'Add to Watch Next',exact:true})).toHaveCount(0);
  await actions.getByRole('button',{name:'Add channel to favourites'}).click();
  await expect(actions.getByRole('button',{name:'Remove channel from favourites'})).toHaveAttribute('aria-pressed','true');
  await actions.getByRole('button',{name:'Mark latest watched',exact:true}).click();
  await expect(actions.getByRole('button',{name:'Mark latest unwatched',exact:true})).toHaveAttribute('aria-pressed','true');
  await actions.getByRole('button',{name:'Mark latest unwatched',exact:true}).click();
  await expect(actions.getByRole('button',{name:'Mark latest watched',exact:true})).toHaveAttribute('aria-pressed','false');
  await page.getByRole('link',{name:'Home',exact:true}).click();
  const next=page.getByRole('region',{name:'Watch Next'});
  await next.getByRole('button',{name:/Test YouTube upload/}).click({button:'right'});
  const menu=page.getByRole('dialog',{name:'Test YouTube upload',exact:true});
  await menu.getByRole('button',{name:'Remove from Watch Next',exact:true}).click();
  await expect(menu).toHaveCount(0);
  await page.getByRole('link',{name:'YouTube',exact:true}).click();
  await channel.click();
  await expect(actions.getByRole('button',{name:'Add to Watch Next',exact:true})).toHaveAttribute('aria-pressed','false');
  await actions.getByRole('button',{name:'Add to Watch Next',exact:true}).click();
  await expect(actions.getByRole('button',{name:'Add to Watch Next',exact:true})).toHaveCount(0);
  await expect.poll(()=>page.evaluate(()=> (window as any).a3Test.requests.filter((r:any)=>r.path==='/api/v1/youtube/watch-next').map((r:any)=>r.body.action))).toEqual(['hide','add']);
});


test('YouTube favourites contain channels only and watched latest uploads never fall back', async ({page})=>{
  await page.addInitScript(() => localStorage.setItem('test-youtube-connected', '1'));
  await page.goto('/');
  await page.reload();
  await expect(page.getByText('Authorized test movie', { exact: true })).toBeVisible();
  await page.getByRole('link',{name:'YouTube',exact:true}).click();
  const subs=page.getByRole('complementary',{name:'Subscriptions',exact:true});
  const channel=subs.getByRole('button',{name:'Test YouTube channel',exact:true});
  const feed=page.getByRole('region',{name:'YouTube videos'});
  await expect(feed.locator('.card-link')).toHaveCount(1);
  await expect(feed.getByRole('button',{name:/Older upload/})).toHaveCount(0);
  await channel.click();
  await expect(feed.locator('.card-link')).toHaveCount(2);
  const video = feed.getByRole('button', { name: 'Test YouTube upload', exact: true });
  await video.focus();
  for (const key of ['ColorF0Red', 'ColorF3Blue']) {
    expect(await page.evaluate(key => window.mediaHubRemoteKey?.(key), key)).toBe(false);
    await expect(video).toBeFocused();
  }
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.evaluate(() => window.mediaHubRemoteKey?.('ColorF2Yellow'));
  await expect(page.getByRole('button', { name: 'Remove channel from favourites' })).toBeVisible();
  await page.evaluate(() => window.mediaHubRemoteKey?.('ColorF1Green'));
  await expect(video.getByRole('img', { name: 'Watched' })).toBeVisible();
  await expect(video.locator('.watched-badge')).toHaveCSS('bottom', '8px');
  await subs.getByRole('button',{name:'Favourites',exact:true}).click();
  await expect(feed.locator('.card-link')).toHaveCount(1);
  await expect(feed.getByRole('img', { name: 'Watched' })).toBeVisible();
  await page.getByRole('button',{name:'Unwatched only',exact:true}).click();
  await expect(feed.locator('.card-link')).toHaveCount(0);
  await page.getByRole('button',{name:'Unwatched only',exact:true}).click();
  await expect(feed.locator('.card-link')).toHaveCount(1);
  await feed.locator('.card-link').first().click({button:'right'});
  await expect(page.getByRole('dialog').getByRole('button',{name:/favourites/i})).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.getByRole('link',{name:'Favourites',exact:true}).click();
  await page.getByRole('button',{name:'YouTube',exact:true}).click();
  const results=page.getByRole('region',{name:'YouTube results'});
  await expect(results.locator('.row-main').filter({hasText:'Test YouTube channel'})).toBeVisible();
  await expect(results.getByRole('button',{name:/Test YouTube upload/})).toHaveCount(0);
  await page.getByRole('link',{name:'Watch History',exact:true}).click();
  await page.getByRole('button',{name:'YouTube',exact:true}).click();
  await expect(results.getByRole('button',{name:/Test YouTube upload/})).toBeVisible();
  await expect(results.getByRole('button',{name:/favourites/i})).toHaveCount(0);
});


test('media list artwork slots align loaded, missing and failed images', async ({page}) => {
  await page.route('**/artwork?**', route=>route.fulfill({
    contentType:'image/svg+xml',
    body:'<svg xmlns="http://www.w3.org/2000/svg" width="40" height="60"><rect width="40" height="60" fill="blue"/></svg>',
  }));
  await page.goto('/');
  await page.getByRole('link',{name:'Search',exact:true}).click();
  await page.getByRole('searchbox',{name:'Search all media'}).fill('authorized');
  const movie=page.locator('.row').filter({hasText:'Authorized test movie'});
  const series=page.locator('.row').filter({hasText:'Authorized test series'});
  const channel=page.locator('.row').filter({hasText:'Authorized test channel'});
  await expect(movie.locator('.row-artwork .thumbnail')).toHaveClass(/is-loaded/);
  await expect(series.locator('.row-artwork-placeholder')).toBeVisible();
  for(const row of [movie,series,channel]) await expect(row.locator('.row-artwork')).toBeVisible();
  for(const width of [1440,1024,390]){
    await page.setViewportSize({width,height:900});
    const titles=await Promise.all([movie,series,channel].map(row=>row.locator('.row-main strong').boundingBox()));
    const slots=await Promise.all([movie,series,channel].map(row=>row.locator('.row-artwork').boundingBox()));
    expect(titles.every(t=>t && Math.abs(t.x-titles[0]!.x)<2)).toBe(true);
    expect(slots.every(t=>t && t.width===68 && t.height===51)).toBe(true);
  }
  await movie.locator('.row-artwork .thumbnail').dispatchEvent('error');
  await expect(movie.locator('.row-artwork-placeholder')).toBeVisible();
  const failed=await movie.locator('.row-main strong').boundingBox();
  const missing=await series.locator('.row-main strong').boundingBox();
  expect(Math.abs(failed!.x-missing!.x)).toBeLessThan(2);
});


test('browse panels fill the available height at desktop and TV sizes', async ({page}) => {
  await page.goto('/');
  await page.evaluate(()=> (window as any).a3Test.connectYouTube());
  for(const section of ['Live TV','Movies','TV Shows','YouTube']){
    await page.getByRole('link',{name:section,exact:true}).click();
    const layout=page.locator(section==='Live TV'?'.live-layout':'.browse-layout');
    await expect(layout.locator('.categories')).toBeVisible();
    for(const height of [720,900,1080,1440]){
      await page.setViewportSize({width:1440,height});
      await expect.poll(()=>layout.evaluate(element=>{
        const main=element.closest('main')!;
        const bottom=main.getBoundingClientRect().bottom-parseFloat(getComputedStyle(main).paddingBottom);
        const categories=element.querySelector('.categories')!.getBoundingClientRect();
        const content=element.querySelector(':scope > section')!.getBoundingClientRect();
        return Math.abs(categories.bottom-bottom)<3 && Math.abs(content.bottom-bottom)<3 &&
          categories.height>0 && getComputedStyle(element.querySelector('.categories')!).overflowY==='auto';
      })).toBe(true);
    }
  }
});

test('Catch-up follows the channel, recordings, dates and Back focus paths', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-second-catchup-channel', '1'));
  await page.goto('/');
  const live = page.getByRole('link', { name: 'Live TV', exact: true });
  await live.click();
  await page.getByRole('button', { name: 'Second archived channel', exact: true }).click();
  await expect(page.locator('.live-preview').getByText('Second archived channel', { exact: true })).toBeVisible();
  const catchupButton = page.getByRole('button', { name: 'Catch-up', exact: true });
  await catchupButton.click();

  const channels = page.locator('.catch-channels');
  const firstChannel = channels.getByRole('button', { name: /^Authorized test channel/ });
  const launchedChannel = channels.getByRole('button', { name: /^Second archived channel/ });
  const watch = page.getByRole('button', { name: 'Watch Archived match', exact: true });
  const dates = page.locator('.dates');
  const activeDate = dates.getByRole('button', { pressed: true });
  const originalDate = await activeDate.innerText();
  const back = page.getByRole('button', { name: 'Back', exact: true });
  const toolbar = page.getByRole('group', { name: 'Browse actions' });
  const gaps = await toolbar.evaluate(group => {
    const tools = group.parentElement!.getBoundingClientRect();
    const actions = group.getBoundingClientRect();
    return { left: actions.left - tools.left, right: tools.right - actions.right };
  });
  expect(gaps.left).toBeGreaterThan(gaps.right);
  expect(Math.abs(gaps.right)).toBeLessThanOrEqual(1);
  await expect(launchedChannel).toBeFocused();
  await expect(watch).toBeVisible();
  await page.keyboard.press('ArrowLeft');
  await expect(page.getByRole('link', { name: 'Catch-up', exact: true })).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(launchedChannel).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(watch).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('button', { name: 'Watch Archived highlights', exact: true })).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(watch).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(activeDate).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(dates.locator('button:focus')).toHaveCount(1);
  await expect(activeDate).toBeFocused();
  await expect(activeDate).not.toHaveText(originalDate);
  await page.keyboard.press('ArrowRight');
  await expect(activeDate).toBeFocused();
  await expect(activeDate).toHaveText(originalDate);
  await page.keyboard.press('ArrowRight');
  await expect(activeDate).toBeFocused();
  await expect(activeDate).toHaveText('Today');
  for (let i=0;i<9;i++) await page.keyboard.press('ArrowLeft');
  await expect(dates.locator('button:focus')).toHaveCount(1);
  for (let i=0;i<9;i++) await page.keyboard.press('ArrowRight');
  await expect(activeDate).toHaveText('Today');
  await expect(activeDate).toBeFocused();
  await expect(watch).toBeVisible();
  await page.keyboard.press('ArrowUp');
  await expect(back).toBeFocused();
  for (const direction of ['Left', 'Up']) {
    await page.keyboard.press(`Arrow${direction}`);
    await expect(back).toBeFocused();
  }
  await page.keyboard.press('ArrowDown');
  await expect(activeDate).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(watch).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(launchedChannel).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(firstChannel).toBeFocused();
  await expect(firstChannel).toHaveAttribute('aria-pressed', 'true');
  await expect(activeDate).toHaveText('Today');
  await expect(watch).toBeVisible();
  // Holding Up must not escape the channel list even when already at its top.
  await page.keyboard.down('ArrowUp');
  for (let i=0;i<8;i++) await page.keyboard.down('ArrowUp');
  await page.keyboard.up('ArrowUp');
  await expect(firstChannel).toBeFocused();
  await page.keyboard.press('ArrowUp');
  const refresh = page.getByRole('button', {name:'Refresh selected catch-up guide', exact:true});
  await expect(refresh).toBeFocused();
  const sort = page.getByRole('button', { name: /^Sort:/ });
  await page.keyboard.press('ArrowRight');
  await expect(sort).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('dialog', { name: 'Sort titles' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(sort).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(refresh).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(back).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(refresh).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(firstChannel).toBeFocused();
  await expect(watch).toBeVisible();
  await page.keyboard.press('ArrowRight');
  await expect(watch).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(firstChannel).toBeFocused();
  await page.getByRole('button', { name: 'Previous day', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Watch Archived match', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Watch Archived match', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests)).toContainEqual(expect.objectContaining({
    path: '/api/v1/playback', method: 'POST', body: expect.objectContaining({ kind: 'catchup', id: 'l1', program: 'p1' }),
  }));
  await expect(page.getByRole('button', { name: 'Go live', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  await expect(page.getByRole('heading', { name: /Live TV \/ Catch-up/ })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: 'Live TV', exact: true })).toBeVisible();
  await expect(catchupButton).toBeFocused();
});

test('catch-up download queues a programme and shows its channel and airtime', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  await page.getByRole('button', { name: 'Catch-up', exact: true }).click();
  const watch = page.getByRole('button', { name: 'Watch Archived match', exact: true });
  const downloadAction = page.getByRole('button', { name: 'Download Archived match', exact: true });
  await expect(watch).toHaveText(/Archived match$/);
  await expect(downloadAction).toBeEmpty();
  await watch.focus();
  await page.keyboard.press('ArrowRight');
  await expect(downloadAction).toBeFocused();
  await page.keyboard.press('Enter');
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests)).toContainEqual(expect.objectContaining({
    path: '/api/v1/transfers', method: 'POST',
    body: { kind: 'catchup', id: 'l1', date: expect.stringMatching(/^\d{4}-\d{2}-\d{2}$/), program: 'p1' },
  }));
  const airtime = await page.evaluate(() => new Date(1700000000 * 1000).toLocaleString([], {
    dateStyle: 'medium', timeStyle: 'short',
  }));
  const download = page.locator('.download-row').filter({ hasText: 'Archived match' });
  await expect(download).toContainText(`Authorized test channel · ${airtime}`);
  await expect(download).toContainText('Queued');
});

test('profile menu traps Tab and playback settings closes before player Back', async ({ page }) => {
  await page.goto('/');
  const toggle = page.locator('.profile-control > button');
  await toggle.click();
  const menu = page.locator('dialog.profile-popover[open]');
  await expect(menu).toBeVisible();
  await menu.getByRole('button', { name: 'Choose connection', exact: true }).focus();
  await page.keyboard.press('Tab');
  await expect(menu.getByRole('button', { name: 'Test profile', exact: true })).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(menu.getByRole('button', { name: 'Choose connection', exact: true })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(toggle).toBeFocused();

  await page.getByRole('button', { name: /Authorized test movie/ }).click();
  const commands = () => page.evaluate(() => (window as any).a3Test.commands);
  await expect.poll(commands).toContainEqual(expect.objectContaining({ type: 'load' }));
  const loaded = (await commands()).find((command: PlayerCommand & { generation: number }) => command.type === 'load');
  await page.evaluate(generation => (window as any).a3Test.emit(generation, {}), loaded.generation);
  const settings = page.getByRole('button', { name: 'Playback settings' });
  await settings.click();
  const speed = page.getByRole('combobox', { name: 'Playback speed' });
  await expect(speed).toBeVisible();
  await speed.selectOption('1.5');
  await expect.poll(commands).toContainEqual({ generation: loaded.generation, type: 'setRate', value: 1.5 });
  await page.keyboard.press('Escape');
  await expect(speed).toHaveCount(0);
  await expect(settings).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  expect(await page.evaluate(() => window.mediaHubBack?.())).toBe(false);
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Movies', exact: true })).toBeVisible();
  await page.getByRole('link', { name: 'Home', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  expect(await page.evaluate(() => window.mediaHubBack?.())).toBe(false);
});


test('directional menu selection keeps focus and does not activate actions', async ({ page }) => {
  await page.goto('/');
  const nav = page.getByRole('navigation', { name: 'Main navigation' });
  const home = nav.getByRole('link', { name: 'Home', exact: true });
  const live = nav.getByRole('link', { name: 'Live TV', exact: true });
  const catchup = nav.getByRole('link', { name: 'Catch-up', exact: true });
  const movies = nav.getByRole('link', { name: 'Movies', exact: true });
  await home.focus();
  await page.keyboard.press('ArrowDown');
  await expect(live).toBeFocused();
  await expect(live).toHaveAttribute('aria-current', 'page');
  await page.keyboard.press('ArrowDown');
  await expect(catchup).toBeFocused();
  await expect(catchup).toHaveAttribute('aria-current', 'page');
  await page.keyboard.press('ArrowDown');
  await expect(movies).toBeFocused();
  await expect(movies).toHaveAttribute('aria-current', 'page');
  await expect(page.getByRole('heading', { name: 'Movies', exact: true })).toBeVisible();
  await page.keyboard.press('ArrowRight');
  const categories = page.locator('.categories');
  const all = categories.getByRole('button', { name: 'All Movies', exact: true });
  const favorites = categories.getByRole('button', { name: 'Favourites', exact: true });
  await expect(all).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(favorites).toBeFocused();
  await expect(favorites).toHaveAttribute('aria-pressed', 'true');
  await expect(favorites).toHaveCSS('outline-style', 'none');
  await page.keyboard.press('ArrowUp');
  await expect(all).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: 'Authorized test movie', exact: true })).toBeVisible();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('button', { name: 'Authorized test movie', exact: true })).toBeFocused();
  await expect(page.getByRole('button', { name: 'Authorized test movie', exact: true })).toHaveCSS('outline-style', 'solid');
  await expect(page.getByText('Real API description')).toHaveCount(0);
  const requests = await page.evaluate(() => (window as any).a3Test.requests);
  expect(requests.some((r: { method: string; path: string }) => r.method === 'POST' && r.path === '/api/v1/playback')).toBe(false);
});

test('live categories preview the first channel and remember the last selection without focus lag', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-second-catchup-channel', '1'));
  await page.goto('/');
  const live = page.getByRole('link', { name: 'Live TV', exact: true });
  await live.click();
  const channels = page.locator('.channel-list');
  const first = channels.getByRole('button', { name: 'Authorized test channel', exact: true });
  const second = channels.getByRole('button', { name: 'Second archived channel', exact: true });
  const preview = page.locator('.live-preview');
  await expect(first).toHaveAttribute('aria-current', 'true');
  await expect(preview.getByText('Authorized test channel', { exact: true })).toBeVisible();
  await first.focus();
  await page.keyboard.press('ArrowDown');
  await expect(second).toBeFocused();
  await expect(second).toHaveAttribute('aria-current', 'true');
  await expect(first).not.toHaveAttribute('aria-current', 'true');
  await expect(preview.getByText('Second archived channel', { exact: true })).toBeVisible();
  await page.locator('.categories').getByRole('button', { name: 'Test category', exact: true }).click();
  await expect(first).toHaveAttribute('aria-current', 'true');
  await expect(preview.getByText('Authorized test channel', { exact: true })).toBeVisible();
  await page.locator('.categories').getByRole('button', { name: 'All Channels', exact: true }).click();
  await expect(second).toHaveAttribute('aria-current', 'true');
  await expect(preview.getByText('Second archived channel', { exact: true })).toBeVisible();
});

test('large catalog prefetch appends only the next page and retains focus beyond 23 pages', async ({ page }) => {
  test.setTimeout(120_000);
  await page.addInitScript(() => localStorage.setItem('test-large-catalog', '1'));
  await page.goto('/');
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  const grid = page.locator('.poster-grid');
  const cards = grid.locator('.card-link');
  await expect(cards).toHaveCount(100);
  for (let batch = 1; batch < 25; batch++) {
    const target = grid.getByRole('button', { name: 'Movie ' + (batch * 100 - 51), exact: true });
    await target.focus();
    await target.scrollIntoViewIfNeeded();
    await expect(target).toBeFocused();
    await expect(cards).toHaveCount((batch + 1) * 100);
    await expect(target).toBeFocused();
    await expect(page.getByRole('link', { name: 'Movies', exact: true })).toHaveAttribute('aria-current', 'page');
  }
  const offsets = await page.evaluate(() => (window as any).a3Test.requests
    .filter((r: any) => r.path?.startsWith('/api/v1/catalog?') && new URL(r.path, location.origin).searchParams.get('kind') === 'movie')
    .map((r: any) => Number(new URL(r.path, location.origin).searchParams.get('offset'))));
  expect(offsets).toEqual(Array.from({ length: 25 }, (_, i) => i * 100));
});

test('held vertical keys stop at episode and channel list boundaries; a tap can exit', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.getByRole('button', { name: 'Authorized test series', exact: true }).click();
  const episode = page.locator('.episode-list .episode > button:first-child').first();
  await episode.focus();
  for (const key of ['ArrowUp', 'ArrowDown']) {
    try {
      for (let i = 0; i < 6; i++) await page.keyboard.down(key);
      await expect(episode).toBeFocused();
    } finally { await page.keyboard.up(key); }
    await expect(episode).toBeFocused();
  }
  await page.keyboard.press('ArrowUp');
  await expect(page.locator('.season-actions button:enabled').first()).toBeFocused();
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  const channel = page.locator('.channel-list .channel-row > button:first-child').first();
  await channel.focus();
  try {
    for (let i = 0; i < 6; i++) await page.keyboard.down('ArrowUp');
    await expect(channel).toBeFocused();
  } finally { await page.keyboard.up('ArrowUp'); }
  await expect(channel).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(page.locator('.heading :focus')).toHaveCount(1);
});

test('catalog headers retrace to the originating pane and focused control', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(()=> (window as any).a3Test.connectYouTube());
  for (const name of ['Movies', 'TV Shows', 'Live TV', 'YouTube']) {
    await page.getByRole('link', { name, exact: true }).click();
    const content = page.locator(name === 'Live TV' ? '.channel-list .channel-row > button:first-child' : '.poster-grid .card-link').first();
    const header = page.locator('.heading [data-browse-toolbar]');
    await content.focus();
    await page.keyboard.press('ArrowUp');
    const sort = header.getByRole('button', { name: /^Sort:/ });
    const search = header.getByRole('searchbox');
    await expect(sort).toBeFocused();
    await expect(search).toHaveCount(0);
    // Search is the last toolbar control in DOM and directional order.
    await expect(header.locator('button:enabled').last()).toHaveAccessibleName(/^(Filter |Search videos)/);
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('ArrowRight');
    await expect(sort).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(content).toBeFocused();
  }
});

test('category editor does not offer parental classification overrides', async ({page}) => {
  await page.goto('/');
  await page.getByRole('link',{name:'Live TV',exact:true}).click();
  await page.getByRole('button',{name:'Edit categories',exact:true}).click();
  const editor=page.getByRole('dialog',{name:'Edit categories',exact:true});
  await expect(editor.getByRole('checkbox').first()).toBeVisible();
  await expect(editor.getByRole('combobox')).toHaveCount(0);
});

test('live recording uses record and stop glyphs instead of download', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  const record = page.getByRole('button', { name: 'Start recording', exact: true });
  await expect(record.locator('[data-icon="record"]')).toBeVisible();
  await record.click();
  await expect(page.getByRole('button', { name: 'Stop recording', exact: true }).locator('[data-icon="stop-recording"]')).toBeVisible();
  await expect(page.locator('.download-row')).toContainText('Recording');
});

test('category keyboard focus stays inside the scrollport', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  await page.getByRole('button', { name: 'Edit categories', exact: true }).click();
  const checkbox = page.getByRole('dialog', { name: 'Edit categories' }).getByRole('checkbox').first();
  await page.keyboard.press('Tab');
  await checkbox.focus();
  await expect.poll(() => checkbox.evaluate(async (element: Element) => {
    const row = element.closest('label')!;
    const list = row.closest('.checkbox-list')!;
    const style = getComputedStyle(row);
    const rect = row.getBoundingClientRect(), bounds = list.getBoundingClientRect();
    return element.matches(':focus-visible') && style.outlineStyle === 'solid' &&
      parseFloat(style.outlineOffset) <= -parseFloat(style.outlineWidth) &&
      getComputedStyle(element).outlineStyle === 'none' &&
      rect.left >= bounds.left && rect.right <= bounds.right;
  })).toBe(true);
});


test('manual Catch-up refresh only requests the selected channel and date', async ({page}) => {
  await page.addInitScript(() => {
    localStorage.setItem('test-empty-catchup', '1');
    localStorage.setItem('test-second-catchup-channel', '1');
  });
  await page.goto('/');
  await page.getByRole('link', {name:'Live TV', exact:true}).click();
  await page.getByRole('button', {name:'Catch-up', exact:true}).click();
  await expect(page.getByText('No archived programmes for this date.')).toBeVisible();
  const requests = () => page.evaluate(() => (window as any).a3Test.requests.filter((r:any) => r.path?.startsWith('/api/v1/catchup?')).map((r:any) => r.path));
  const initial = await requests();
  expect(initial).toHaveLength(1);
  const refresh = page.getByRole('button', {name:'Refresh selected catch-up guide', exact:true});
  await refresh.click();
  await expect(refresh).toHaveAttribute('aria-busy','true');
  await refresh.evaluate(button => (button as HTMLButtonElement).click());
  await expect(page.getByRole('button',{name:'Watch Refreshed recording',exact:true})).toBeVisible();
  await expect(refresh).toBeFocused();
  const result = await requests();
  expect(result).toHaveLength(2);
  expect(await page.evaluate(() => (window as any).a3Test.requests.some((r: any) => r.path?.startsWith('/api/v1/catchup/refresh')))).toBe(false);
  const first = new URL(initial[0], 'https://example.test');
  const forced = new URL(result[1], 'https://example.test');
  expect(forced.searchParams.get('id')).toBe(first.searchParams.get('id'));
  expect(forced.searchParams.get('date')).toBe(first.searchParams.get('date'));
  expect(forced.searchParams.get('force')).toBe('true');
  await expect(page.locator('.catch-channels').getByText('Second archived channel',{exact:true})).toBeVisible();
});
test('failed Catch-up refresh preserves advertised availability', async ({page}) => {
  await page.addInitScript(() => {
    localStorage.setItem('test-empty-catchup','1');
    localStorage.setItem('test-failed-catchup','1');
  });
  await page.goto('/');
  await page.getByRole('link',{name:'Live TV',exact:true}).click();
  await page.getByRole('button',{name:'Catch-up',exact:true}).click();
  await expect(page.getByText('No archived programmes for this date.')).toBeVisible();
  const refresh = page.getByRole('button',{name:'Refresh selected catch-up guide',exact:true});
  await refresh.click();
  await expect(refresh).toHaveAttribute('aria-busy','false');
  await expect(page.locator('.catch-channels').getByText('Authorized test channel',{exact:true})).toBeVisible();
});

test('Catch-up refuses entry to dates or recordings while the selected channel is loading, and resets to Today', async ({page}) => {
  await page.addInitScript(() => {
    localStorage.setItem('test-second-catchup-channel','1');
    localStorage.setItem('test-slow-catchup','1');
  });
  await page.goto('/');
  await page.getByRole('link',{name:'Live TV',exact:true}).click();
  await page.getByRole('button',{name:'Catch-up',exact:true}).click();
  const channels = page.locator('.catch-channels');
  const first = channels.getByRole('button',{name:/^Authorized test channel/});
  const second = channels.getByRole('button',{name:/^Second archived channel/});
  const dates = page.locator('.dates');
  const guide = page.locator('.guide');
  const watch = guide.getByRole('button',{name:'Watch Archived match',exact:true});
  await expect(watch).toBeVisible();
  await dates.getByRole('button',{name:'Today',exact:true}).click();
  await page.keyboard.press('ArrowLeft');
  await expect(dates.getByRole('button',{pressed:true})).not.toHaveText('Today');
  await second.click();
  await expect(dates.getByRole('button',{pressed:true})).toHaveText('Today');
  await expect(guide).toHaveAttribute('aria-busy','true');
  await page.keyboard.press('ArrowRight');
  await expect(second).toBeFocused();
  await expect(watch).toBeVisible();
  await expect(second).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(watch).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(second).toBeFocused();
  await page.keyboard.down('ArrowUp');
  for(let i=0;i<8;i++) await page.keyboard.down('ArrowUp');
  await page.keyboard.up('ArrowUp');
  await expect(first).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(page.getByRole('button',{name:'Refresh selected catch-up guide',exact:true})).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(page.getByRole('button',{name:'Back',exact:true})).toBeFocused();
});

test('episode order persists, resets to the first visible row, and large seasons are windowed', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('test-large-episodes','1'));
  await page.goto('/');
  await page.getByRole('link',{name:'TV Shows',exact:true}).click();
  await page.getByRole('button',{name:'Authorized test series',exact:true}).click();
  const rows=page.locator('.episode-list .episode');
  const first=rows.first().locator('button').first();
  await expect(first).toHaveText('Episode 10000');
  expect(await rows.count()).toBeLessThan(60);
  await expect(page.locator('.detail-hero .artwork-placeholder')).toBeVisible();
  await first.focus();
  for(let i=0;i<65;i++) await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('button',{name:'Episode 9935',exact:true})).toBeFocused();
  expect(await rows.count()).toBeLessThan(60);
  await page.getByRole('button',{name:'Oldest first',exact:true}).click();
  await expect(first).toHaveText('Episode 1');
  await expect(first).toBeFocused();
  await page.getByRole('button',{name:'Back',exact:true}).click();
  await page.getByRole('button',{name:'Authorized test series',exact:true}).click();
  await expect(first).toHaveText('Episode 1');
  await expect(page.getByRole('button',{name:'Newest first',exact:true})).toHaveAttribute('aria-pressed','false');
});

test('Watch Next remains a focused toggle when removed and added', async ({page}) => {
  await page.goto('/');
  await page.getByRole('link',{name:'TV Shows',exact:true}).click();
  await page.getByRole('button',{name:'Authorized test series',exact:true}).click();
  const toggle=page.locator('[data-focus-id="detail-watch-next"]');
  await expect(toggle).toHaveAttribute('aria-pressed','true');
  await toggle.focus();
  await page.keyboard.press('Enter');
  await expect(toggle).toHaveAttribute('aria-pressed','false');
  await expect(toggle).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(toggle).toHaveAttribute('aria-pressed','true');
  await expect(toggle).toBeFocused();
});

test('a stalled portal details request leaves navigation and favourites usable', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('test-slow-failing-details','1'));
  await page.goto('/');
  await page.getByRole('link',{name:'Movies',exact:true}).click();
  await page.getByRole('button',{name:'Authorized test movie',exact:true}).click();
  await expect(page.getByText('Still waiting for title details. You can continue browsing.')).toBeVisible();
  const favorite=page.getByRole('button',{name:'Add Authorized test movie to favourites',exact:true});
  await favorite.click();
  await expect(page.getByRole('button',{name:'Remove Authorized test movie from favourites',exact:true})).toBeFocused();
  await expect(page.getByRole('alert').filter({hasText:'The IPTV portal did not respond in time.'})).toBeVisible();
  await page.getByRole('button',{name:'Back',exact:true}).click();
  await expect(page.getByRole('button',{name:'Authorized test movie',exact:true})).toBeVisible();
});


for (const [path, action, original] of [
  ['favorites', 'favorite', 'false'], ['watch', 'watched', 'false'], ['watch-next', 'watch-next', 'true'],
] as const) {
  test('optimistic ' + action + ' rolls back in place on failure', async ({ page }) => {
    await page.addInitScript(key => localStorage.setItem('hold-write', key), path);
    await page.goto('/');
    await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
    await page.getByRole('button', { name: 'Authorized test series', exact: true }).click();
    const button = page.locator('[data-focus-id="detail-' + action + '"]');
    await expect(button).toHaveAttribute('aria-pressed', original);
    await button.click();
    await expect(button).toHaveAttribute('aria-pressed', String(original !== 'true'));
    await expect(button).toBeFocused();
    await page.evaluate(() => (window as any).a3Test.rejectWrite());
    await expect(button).toHaveAttribute('aria-pressed', original);
    await expect(button).toBeFocused();
    await expect(page.getByRole('alert')).toBeVisible();
  });
}

test('Back cancels the pending metadata read by request ID', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-slow-failing-details', '1'));
  await page.goto('/');
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await page.getByRole('button', { name: 'Authorized test movie', exact: true }).click();
  const requests = () => page.evaluate(() => (window as any).a3Test.requests);
  await expect.poll(async () => (await requests()).some((r: any) => r.path?.startsWith('/api/v1/details?'))).toBe(true);
  const read = (await requests()).findLast((r: any) => r.path?.startsWith('/api/v1/details?'));
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  await expect.poll(requests).toContainEqual({ type: 'cancelRead', requestId: read.requestId });
  await expect(page.getByRole('button', { name: 'Authorized test movie', exact: true })).toBeVisible();
});

test('changing channel cancels manual Catch-up refresh and ignores the previous failure', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('test-second-catchup-channel', '1');
    localStorage.setItem('test-held-catchup', '1');
  });
  await page.goto('/');
  await page.getByRole('link', { name: 'Catch-up', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Watch Archived match', exact: true })).toBeVisible();
  const refresh = page.getByRole('button', { name: 'Refresh selected catch-up guide', exact: true });
  await refresh.click();
  await page.locator('.catch-channels').getByRole('button', { name: /^Second archived channel/ }).click();
  await expect(refresh).toHaveAttribute('aria-busy', 'false');
  await expect.poll(() => page.evaluate(() => {
    const requests = (window as any).a3Test.requests;
    const forced = requests.find((r: any) => r.path?.includes('force=true'));
    return !!forced && requests.some((r: any) => r.type === 'cancelRead' && r.requestId === forced.requestId);
  })).toBe(true);
  await page.evaluate(() => (window as any).a3Test.failRefresh());
  await expect(page.locator('.guide h2')).toHaveText('Second archived channel');
  await expect(page.locator('.catch-channels').getByRole('alert')).toHaveCount(0);
});

test('portal editor retries failed settings without reopening', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-fail-settings', '1'));
  await page.goto('/');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Edit Test portal', exact: true }).click();
  const editor = page.getByRole('dialog', { name: 'Edit portal', exact: true });
  await editor.getByRole('button', { name: 'Retry', exact: true }).click();
  await expect(editor.getByLabel('Portal URL', { exact: true })).toHaveValue('https://portal.example/stalker_portal');
});

test('TV update check requires explicit activation and sends no URL or server credentials', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  const button = page.getByRole('button', { name: 'Check for app updates', exact: true });
  await button.focus();
  const checks = () => page.evaluate(() => (window as any).a3Test.commands.filter((cmd: any) => cmd.type === 'checkForUpdates'));
  expect(await checks()).toEqual([]);
  await page.keyboard.press('Enter');
  await expect.poll(checks).toEqual([{ type: 'checkForUpdates' }]);
});

test('title information presents artwork, synopsis and credits at TV, desktop and phone widths', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-title-info', [
    'Year: 2024', 'Plot: A radio astronomer discovers a pattern in the static during her final night at an observatory high in the mountains.',
    'Director: Lia Chen', 'Actors: Sam Davis, Jules Jackson, Mina Singh, Rowan Gray, Alex Morgan, Casey Bennett',
  ].join('\n')));
  await page.goto('/');
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await page.getByRole('button', { name: 'Authorized test movie', exact: true }).click({ button: 'right' });
  await page.getByRole('button', { name: 'Title information', exact: true }).click();
  const info = page.getByRole('dialog', { name: 'Authorized test movie' });
  await expect(info.getByRole('heading', { name: 'Synopsis' })).toBeVisible();
  await expect(info.locator('.artwork')).toBeVisible();
  await expect(info.locator('dt')).toHaveText(['Director', 'Cast']);
  await expect(info.locator('dd').first()).toHaveText('Lia Chen');
  for (const [width, height] of [[1440, 810], [1280, 720], [360, 400]]) {
    await page.setViewportSize({ width, height });
    await expect(info).toBeVisible();
    expect(await info.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  }
  await page.keyboard.press('ArrowDown');
  await expect.poll(() => info.evaluate(el => el.scrollTop)).toBeGreaterThan(0);
  await page.keyboard.press('Escape');
  await expect(info).toHaveCount(0);
});

test('catalog grid and list expose title actions without navigating to details', async ({ page }) => {
  await page.goto('/');
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  const dialog = page.getByRole('dialog');
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  const movie = page.getByRole('button', { name: /^Authorized test movie/ });
  await movie.click({ button: 'right' });
  for (const name of ['Resume movie', 'Download movie', 'Mark movie watched', 'Title information']) {
    await expect(dialog.getByRole('button', { name })).toBeEnabled();
  }
  await button('Mark movie watched').click();
  await expect(dialog).toHaveCount(0);
  await button('List view').click();
  await movie.click({ button: 'right' });
  await expect(button('Mark movie unwatched')).toBeEnabled();
  await page.keyboard.press('Escape');
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  const show = button('Authorized test series');
  await show.click({ button: 'right' });
  await expect(dialog.getByRole('button', { name: 'Resume', exact: true })).toBeEnabled();
  await expect(button('Mark series watched')).toBeEnabled();
  await button('Download series').click();
  await expect(page.getByRole('dialog', { name: 'Download series?' })).toBeVisible();
  await button('Cancel').click();
  await button('List view').click();
  await show.click({ button: 'right' });
  await button('Remove from Watch Next').click();
  await expect(dialog).toHaveCount(0);
  await show.click({ button: 'right' });
  await expect(button('Add to Watch Next')).toBeEnabled();
  await button('Title information').click();
  await expect(dialog.getByRole('button', { name: 'Title information' })).toHaveCount(0);
  await expect(dialog).toBeVisible();
  await expect(page.locator('.detail-hero')).toHaveCount(0);
});

test('episode menu updates watch state directly without confirmation or launching player', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.getByRole('button', { name: 'Authorized test series', exact: true }).click();
  const episode = page.getByRole('button', { name: 'Real episode', exact: true });
  await episode.focus();
  await page.keyboard.down('Enter');
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Play from beginning' })).toHaveCount(0);
  await page.keyboard.up('Enter');
  await page.getByRole('button', { name: 'Watch from this episode', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.locator('.player-overlay')).toHaveCount(0);
  const actions = () => page.evaluate(() => (window as any).a3Test.requests.filter((r:any) =>
    (r.path === '/api/v1/watch' && r.method === 'PUT') || r.path === '/api/v1/playback').map((r:any)=>r.body));
  const target = { id: 's1', season: 'season/1', episode: 'episode/1' };
  await expect.poll(actions).toEqual([{ kind: 'startfrom', ...target }]);
});

test('Watch from this episode remains available before all seasons finish loading', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-scoped-jump', '1'));
  await page.goto('/');
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.getByRole('button', { name: 'Authorized test series', exact: true }).click();
  const ep = page.getByRole('button', { name: 'Season two premiere', exact: true });
  await ep.click({ button: 'right' });
  const dialog = page.getByRole('dialog', { name: 'Season two premiere', exact: true });
  await expect(dialog.getByRole('button', { name: 'Watch from this episode', exact: true })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Play from beginning' })).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Watch from this episode', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.locator('.player-overlay')).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests.filter((r: any) =>
    (r.path === '/api/v1/watch' && r.method === 'PUT') || r.path === '/api/v1/playback').map((r: any) => r.body))).toEqual([
    { kind: 'startfrom', id: 's1', season: 'season/2', episode: 'episode/3' },
  ]);
});

test('episode pointer long-press and remote long-press context menu open popup and dismiss cleanly on back', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'TV Shows', exact: true }).click();
  await page.getByRole('button', { name: 'Authorized test series', exact: true }).click();
  const episode = page.getByRole('button', { name: 'Real episode', exact: true });
  const box = (await episode.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  const dialog = page.getByRole('dialog', { name: 'Real episode', exact: true });
  await expect(dialog).toBeVisible();
  await page.mouse.up();
  await expect(dialog).toBeVisible();
  expect(await page.evaluate(() => (window as any).mediaHubBack())).toBe(true);
  await expect(dialog).toHaveCount(0);

  // Android RemoteWebView FLAG_LONG_PRESS fallback dispatches contextmenu(button: 0, detail: 0).
  await episode.focus();
  await episode.evaluate(el => el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 0, detail: 0 })));
  await expect(dialog).toBeVisible();
  expect(await page.evaluate(() => (window as any).mediaHubBack())).toBe(true);
  await expect(dialog).toHaveCount(0);

  // Subsequent normal click still plays the episode without being swallowed by held state.
  await episode.click();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests.some((r: any) => r.path === '/api/v1/playback'))).toBe(true);
});

test('Continue Watching removal sends a dismissal instead of marking watched', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('region', {name:'Continue Watching'}).getByRole('button', {name:/Authorized test movie/}).click({button:'right'});
  await page.getByRole('button', {name:'Remove from Continue Watching'}).click();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests)).toContainEqual(expect.objectContaining({
    path:'/api/v1/watch', method:'PUT', body:{kind:'dismiss',id:'m/1'}
  }));
});

test('failed pause checkpoint survives closing and reload, then clears on acknowledgement', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => localStorage.setItem('test-save-failure', '1'));
  await page.getByRole('region', {name:'Continue Watching'}).getByRole('button', {name:/Authorized test movie/}).click();
  await page.waitForFunction(() => (window as any).a3Test.commands.some((c:any) => c.type === 'load'));
  await page.evaluate(() => {
    const tv = (window as any).a3Test;
    const id = tv.commands.find((c:any) => c.type === 'load').generation;
    tv.emit(id, {});
    const now = performance.now();
    Object.defineProperty(performance, 'now', { configurable:true, value: () => now + 2200 });
    tv.emit(id, {status:'paused', positionMs:49000});
    delete (performance as any).now;
  });
  const pending = () => page.evaluate(() => Object.keys(localStorage)
    .filter(k => k.startsWith('media-hub-progress:')).map(k => JSON.parse(localStorage.getItem(k)!)));
  await expect.poll(pending).toHaveLength(1);
  await page.getByRole('button', {name:'Back',exact:true}).click();
  await page.waitForFunction(() => (window as any).a3Test.requests.some((r:any) => r.method === 'DELETE'));
  const [entry] = await pending();
  expect(entry).toEqual({ id:7, key:expect.any(String), progress:{position:49,duration:100,played:2,finished:false} });
  await page.evaluate(() => localStorage.removeItem('test-save-failure'));
  await page.reload();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests)).toContainEqual(expect.objectContaining({
    method:'PUT', path:'/api/v1/playback/7', idempotencyKey:entry.key, body:entry.progress,
  }));
  await expect.poll(pending).toEqual([]);
});

test('Live TV retains cached programmes and clears the busy warning after Retry guide', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-busy-guide', '1'));
  await page.goto('/');
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  await page.waitForFunction(() => (window as any).a3Test.commands.some((c:any) => c.type === 'load'));
  await page.evaluate(() => {
    const tv = (window as any).a3Test;
    tv.emit(tv.commands.find((c:any) => c.type === 'load').generation, {});
  });
  await expect(page.getByText('Next program')).toBeVisible();
  await expect(page.getByText(/portal is handling another request/)).toBeVisible();
  await page.getByRole('button', {name:'Retry guide'}).click();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests
    .filter((r:any) => r.path?.startsWith('/api/v1/epg?')).map((r:any) => r.path)))
    .toEqual(['/api/v1/epg?id=l1&force=false','/api/v1/epg?id=l1&force=true']);
  await expect(page.getByText(/Showing cached guide/)).toHaveCount(0);
  await expect(page.getByText('Next program')).toBeVisible();
});


test('Downloads remote enters the list and navigates actions by row', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-download-navigation', '1'));
  await page.goto('/');
  const home = page.getByRole('link', {name:'Home',exact:true});
  await expect(home).toBeVisible();
  // Begin at the current sidebar entry. Subsequent navigation uses the remote.
  await home.focus();
  const downloads = page.getByRole('link', {name:'Downloads',exact:true});
  for (let i = 0; i < 9; i++) {
    if (await downloads.evaluate(el => el === document.activeElement)) break;
    await page.keyboard.press('ArrowDown');
  }
  await expect(downloads).toBeFocused();
  await expect(downloads).toHaveAttribute('aria-current','page');
  await page.keyboard.press('ArrowRight');
  const all = page.getByRole('button', {name:'All (4)',exact:true});
  await expect(all).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(all).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('button', {name:'Play',exact:true})).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('button', {name:'Delete Saved movie'})).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('button', {name:'Delete Live capture'})).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(page.getByRole('button', {name:'Stop recording'})).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('button', {name:'Retry',exact:true})).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('button', {name:'Delete Stopped capture'})).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('button', {name:'Delete Stopped capture'})).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(page.getByRole('button', {name:'Delete Failed movie'})).toBeFocused();
  for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowUp');
  await expect(all).toBeFocused();
  for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowRight');
  const queued = page.getByRole('button', {name:'Queued (0)',exact:true});
  await expect(queued).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(queued).toBeFocused();
  await queued.blur();
  await page.keyboard.press('ArrowUp');
  await expect(queued).toBeFocused();
});

test('Downloads returns focus to the selected tab after deleting its last row', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-download-navigation', '1'));
  await page.goto('/');
  await page.getByRole('link', {name:'Downloads',exact:true}).click();
  const completed = page.getByRole('button', {name:/^Completed/});
  await page.getByRole('button', {name:'All (4)',exact:true}).focus();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await expect(completed).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('button', {name:'Delete Saved movie'})).toBeFocused();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog', {name:'Delete download?'});
  await expect(dialog).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('button', {name:'Delete Saved movie'})).toBeFocused();
  await page.keyboard.press('Enter');
  await dialog.getByRole('button', {name:'Delete',exact:true}).click();
  await expect(completed).toHaveText('Completed (0)');
  await expect(completed).toBeFocused();
});

test('remote settings retain D-pad focus through asynchronous operations and local disable', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.locator('.settings-nav').getByRole('button', { name: 'Remote control', exact: true }).click();
  const panel = page.locator('.remote-settings');
  await expect(panel.getByRole('heading', { name: 'Remote control is off' })).toBeVisible();
  await expect(panel.getByText('d'.repeat(64), { exact: true })).toBeHidden();
  const nameInput = panel.getByRole('textbox', { name: 'TV name' });
  const nameInputStyle = await panel.locator('.remote-name-field').evaluate(node => ({
    background: getComputedStyle(node).backgroundColor,
    color: getComputedStyle(node).color,
    borderRadius: getComputedStyle(node).borderRadius,
  }));
  expect(nameInputStyle.background).not.toBe('rgb(239, 239, 239)');
  expect(nameInputStyle.color).not.toBe('rgb(0, 0, 0)');
  expect(nameInputStyle.borderRadius).not.toBe('0px');
  for (const size of [{ width: 1280, height: 720 }, { width: 1920, height: 1080 }]) {
    await page.setViewportSize(size);
    const actions = panel.locator('.remote-setting-row > .button');
    const positions = await actions.evaluateAll(nodes => nodes.map(node => Math.round(node.getBoundingClientRect().right)));
    expect(new Set(positions).size).toBe(1);
    const nameInput = panel.getByRole('textbox', { name: 'TV name' });
    const saveName = panel.getByRole('button', { name: 'Save name' });
    const [inputBox, saveBox] = await Promise.all([panel.locator('.remote-name-field').boundingBox(), saveName.boundingBox()]);
    expect(inputBox).not.toBeNull(); expect(saveBox).not.toBeNull();
    expect(Math.abs(inputBox!.y + inputBox!.height / 2 - (saveBox!.y + saveBox!.height / 2))).toBeLessThan(1);
    expect(Math.round(saveBox!.x - inputBox!.x - inputBox!.width)).toBe(10);
  }
  await nameInput.focus();
  expect(await panel.locator('.remote-name-field').evaluate(node => getComputedStyle(node).boxShadow)).not.toBe('none');
  const activate = async (id: string) => {
    const button = panel.locator(`[data-focus-id="${id}"]`);
    await expect(button).toBeEnabled();
    await page.evaluate(() => (window as any).a3Test.holdRemote());
    await button.focus();
    await page.keyboard.press('Enter');
    await expect(button).toHaveAttribute('aria-disabled', 'true');
    await expect(button).toBeFocused();
    await page.evaluate(() => (window as any).a3Test.releaseRemote());
    await expect(button).toBeEnabled();
    await expect(button).toBeFocused();
  };
  await activate('remote-toggle');
  await expect(panel.getByRole('button', { name: 'Disable', exact: true })).toBeFocused();
  await expect(panel.getByText('d'.repeat(64), { exact: true })).toBeHidden();
  await panel.getByRole('textbox', { name: 'TV name' }).fill('Den');
  await activate('remote-name');
  await activate('remote-boot');
  await expect(panel.getByRole('button', { name: 'On', exact: true })).toBeFocused();
  await activate('remote-rotate');
  await activate('remote-permission');
  await expect(panel.getByText('Allowed to open Media Hub for a play request.', { exact: true })).toBeVisible();
  await activate('remote-toggle');
  await expect(panel.getByRole('button', { name: 'Enable remote control' })).toBeFocused();
  await expect(panel.getByText('Server hasn’t confirmed removal of 1 device credential.')).toBeVisible();
  await expect(panel.getByText('d'.repeat(64), { exact: true })).toBeHidden();
  await panel.getByText('Show device IDs', { exact: true }).click();
  await expect(panel.getByText('d'.repeat(64), { exact: true })).toBeVisible();
  await panel.getByText('Show device IDs', { exact: true }).click();
  await expect(panel.getByText('d'.repeat(64), { exact: true })).toBeHidden();
  await activate('remote-toggle');
  await expect(panel.getByRole('button', { name: 'Disable', exact: true })).toBeFocused();
});

test('compact catalog jumps to item 6000 without replaying rich pages', async ({page})=>{
  await page.addInitScript(()=>localStorage.setItem('test-compact-catalog','1'));
  await page.goto('/');
  await page.getByRole('link',{name:'Movies',exact:true}).click();
  const grid=page.locator('.catalog-virtual-grid');
  const first=grid.getByRole('button',{name:'Compact movie 0000',exact:true});
  const last=grid.getByRole('button',{name:'Compact movie 5999',exact:true});
  await first.focus();
  await page.keyboard.press('End');
  await expect(last).toBeFocused();
  expect(await grid.locator('.card-link').count()).toBeLessThanOrEqual(120);
  const requests=await page.evaluate(()=>(window as any).a3Test.requests.filter((r:any)=>r.path?.startsWith('/api/v1/catalog?')));
  expect(requests.length).toBeLessThanOrEqual(2);
  await page.getByRole('button',{name:'Filter movies',exact:true}).click();
  await page.getByRole('searchbox',{name:'Filter movies'}).fill('5999');
  await expect(last).toBeVisible();
  await expect(grid.locator('.card-link')).toHaveCount(1);
  await last.click({ button: 'right' });
  await expect(page.getByRole('dialog', { name: 'Compact movie 5999' }).getByRole('button', { name: 'Download movie' })).toBeEnabled();
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'List view', exact: true }).click();
  await page.locator('.row-main').filter({ hasText: 'Compact movie 5999' }).click({ button: 'right' });
  await expect(page.getByRole('dialog').getByRole('button', { name: 'Mark movie watched' })).toBeEnabled();
});

test('oversized catalog jumps directly to final rich window and keeps bounded DOM',async({page})=>{
  await page.addInitScript(()=>localStorage.setItem('test-oversized-catalog','1'));
  await page.goto('/');
  await page.getByRole('link',{name:'Movies',exact:true}).click();
  const grid=page.locator('.catalog-virtual-grid');
  const first=grid.getByRole('button',{name:'Window movie 00000',exact:true});
  const last=grid.getByRole('button',{name:'Window movie 43999',exact:true});
  await expect(first).toBeVisible();
  await first.focus();
  await page.keyboard.press('End');
  await expect(last).toBeFocused();
  expect(await grid.locator('.card-link').count()).toBeLessThanOrEqual(120);
  const offsets=await page.evaluate(()=>(window as any).a3Test.requests.filter((r:any)=>r.path?.startsWith('/api/v1/catalog?')&&new URL(r.path,location.origin).searchParams.get('window')==='true').map((r:any)=>Number(new URL(r.path,location.origin).searchParams.get('offset'))));
  expect(offsets).toContain(43900);
  expect(offsets.length).toBeLessThanOrEqual(4);
  await page.getByRole('button',{name:'Filter movies',exact:true}).click();
  await page.getByRole('searchbox',{name:'Filter movies'}).fill('43999');
  await expect(last).toBeVisible();
  await expect(grid.locator('.card-link')).toHaveCount(1);
  await last.focus();
  const top = await grid.evaluate(node => node.getBoundingClientRect().top);
  await page.evaluate(() => window.mediaHubRemoteKey?.('ColorF2Yellow'));
  const refresh = page.getByRole('status', { name: 'Refreshing results' });
  await expect(refresh).toBeVisible();
  await expect(refresh).toHaveCSS('position', 'fixed');
  expect(await grid.evaluate(node => node.getBoundingClientRect().top)).toBe(top);
  await expect(refresh).toHaveCount(0);
  await expect(last).toBeFocused();
});


test('large live and Catch-up channel lists jump directly to the final window',async({page})=>{
  await page.addInitScript(()=>localStorage.setItem('test-live-window','1'));
  await page.goto('/');
  for(const view of ['Live TV','Catch-up']) await test.step(view,async()=>{
    await page.getByRole('link',{name:view,exact:true}).click();
    const list=page.locator('.catalog-virtual-list');
    const prefix=view==='Live TV'?'live':'catchup';
    const first=list.locator(`button[data-focus-id="${prefix}:l1"]`);
    const last=list.locator(`button[data-focus-id="${prefix}:l1200"]`);
    // Catch-up row buttons include the availability subtitle in their accessible name.
    await expect(first).toBeVisible();
    await expect(first).toContainText('Window channel 0000');
    await first.focus();
    await page.keyboard.press('End');
    await expect(last).toBeFocused();
    await expect(last).toContainText('Window channel 1199');
    expect(await list.locator('[data-catalog-index]').count()).toBeLessThanOrEqual(120);
    await page.keyboard.press('Home');
    await expect(first).toBeFocused();
  });
});

test('Catch-up anchors, filters across windows and restores moved favourites', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('test-catchup-window', '1'));
  await page.goto('/');
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  const liveSort = page.getByRole('button', { name: /^Sort:/ });
  await expect(liveSort).toHaveAccessibleName('Sort: Recently played');
  await page.getByRole('button', { name: 'Catch-up', exact: true }).click();
  const row = page.locator('button[data-focus-id="catchup:l205"]');
  await expect(row).toHaveAttribute('aria-pressed', 'true');
  await expect(row.locator('xpath=ancestor::*[@data-catalog-index]')).toHaveAttribute('data-catalog-index', '204');
  const requests = () => page.evaluate(() => (window as any).a3Test.requests.filter((r: any) => r.path?.startsWith('/api/v1/catchup/channels')).map((r: any) => r.path));
  expect(await requests()).toEqual([expect.stringContaining('anchor=l205')]);
  const previousDay = page.getByRole('button', { name:'Previous day', exact:true });
  await previousDay.click();
  const date = await page.locator('.dates button[aria-pressed="true"]').innerText();
  const heart = page.getByRole('button', { name: /^(Add|Remove) Window channel 0204/ });
  await heart.click();
  await expect(row.locator('xpath=ancestor::*[@data-catalog-index]')).toHaveAttribute('data-catalog-index', '0');
  await expect(heart).toBeFocused();
  await expect(page.locator('.dates button[aria-pressed="true"]')).toHaveText(date);
  await page.evaluate(() => localStorage.setItem('hold-write', 'favorites'));
  await heart.click();
  await expect(heart).toHaveAttribute('aria-pressed', 'false');
  await page.evaluate(() => (window as any).a3Test.rejectWrite());
  await expect(heart).toHaveAttribute('aria-pressed', 'true');
  await expect(row.locator('xpath=ancestor::*[@data-catalog-index]')).toHaveAttribute('data-catalog-index', '0');
  const filterButton = page.getByRole('button', { name: 'Filter channels', exact: true });
  await filterButton.click();
  const box = page.getByRole('searchbox', { name: 'Filter channels' });
  await expect(box).toBeFocused();
  await box.fill('0001');
  await expect.poll(requests).toContainEqual(expect.stringContaining('q=0001'));
  await box.fill('1199');
  const last = page.getByRole('button', { name: /^Window channel 1199/ });
  await expect(last).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('.dates button[aria-pressed="true"]')).toHaveText('Today');
  await page.evaluate(() => (window as any).a3Test.releaseOldCatchup());
  await expect(last).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: /^Window channel 0001/ })).toHaveCount(0);
  await box.fill('no matches');
  await expect(page.getByText('No matching catch-up channels')).toBeVisible();
  await expect(page.locator('.guide h2')).toHaveCount(0);
  await page.getByRole('button', { name: 'Clear search' }).click();
  await expect(last).toHaveAttribute('aria-pressed', 'true');
  await expect(filterButton).toBeFocused();
  await page.getByRole('button', { name: 'Pin favourites' }).click();
  await expect.poll(requests).toContainEqual(expect.stringContaining('pin_favorites=false'));
  await page.getByRole('button', { name: /^Sort:/ }).click();
  await page.getByRole('button', { name: 'Channel number (descending)' }).click();
  await expect(last.locator('xpath=ancestor::*[@data-catalog-index]')).toHaveAttribute('data-catalog-index', '0');
  await page.evaluate(() => localStorage.setItem('test-catchup-conflicts', '2'));
  const beforeConflict = (await requests()).length;
  await last.focus();
  await page.keyboard.press('End');
  await expect.poll(async () => (await requests()).slice(beforeConflict)).toContainEqual(expect.stringContaining('anchor=l1200'));
  await expect(last).toBeFocused();
  await page.keyboard.press('End');
  await expect(page.locator('.catch-channels').getByRole('alert')).toContainText('Catch-up channels changed while loading.');
  await expect(last).toHaveCount(0);
  await page.getByRole('button', { name:'Retry', exact:true }).click();
  await expect(last).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('link', { name: 'Live TV', exact: true }).click();
  await expect(liveSort).toHaveAccessibleName('Sort: Recently played');
});

test('Catch-up retains Back and Refresh on older servers', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('test-legacy-catchup', '1'));
  await page.goto('/');
  await page.getByRole('link', { name:'Catch-up', exact:true }).click();
  const heading = page.locator('.page-catch-up .heading');
  await expect(heading.getByRole('button')).toHaveCount(2);
  await expect(heading.getByRole('button', { name:'Refresh selected catch-up guide' })).toBeEnabled();
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests.filter((r: any) =>
    r.path?.startsWith('/api/v1/catchup/channels')).map((r: any) => r.path))).toEqual(['/api/v1/catchup/channels']);
});

test('resync keeps the current title only for the same provider generation', async ({page}) => {
  await page.goto('/');
  await page.getByRole('link', {name:'Movies',exact:true}).click();
  await page.getByRole('button', {name:'Authorized test movie',exact:true}).click();
  const play = page.locator('[data-focus-id="detail-play"]');
  await expect(play).toBeVisible();
  const reconnect = (replace: boolean) => page.evaluate(replace => {
    const tv = (window as any).a3Test;
    tv.event('offline');
    if (replace) localStorage.setItem('test-generation', '2');
    tv.event('resync');
  }, replace);
  const reads = () => page.evaluate(() => (window as any).a3Test.requests.filter(
    (r:any) => r.path?.startsWith('/api/v1/watch?')).length);
  const before = await reads();
  await reconnect(false);
  await expect.poll(reads).toBeGreaterThan(before);
  await expect(play).toBeVisible();
  await reconnect(true);
  await expect(page.locator('[data-focus-id="nav:Home"]')).toHaveAttribute('aria-current','page');
  await expect(play).toHaveCount(0);
  expect(await page.evaluate(() => window.mediaHubBack?.())).toBe(false);
});

test('Android hardware transport and scoped color shortcuts', async ({ page }) => {
  await page.goto('/');
  const key = (value: string) => page.evaluate(value => window.mediaHubRemoteKey?.(value), value);
  const commands = () => page.evaluate(() => (window as any).a3Test.commands as (PlayerCommand & { generation: number })[]);
  await page.getByRole('button', { name: /Authorized test movie/ }).click();
  await expect.poll(async () => (await commands()).some(c => c.type === 'load')).toBe(true);
  const generation = (await commands()).find(c => c.type === 'load')!.generation;
  await page.evaluate(id => (window as any).a3Test.emit(id, {}), generation);
  await expect(page.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  await key('MediaRewind');
  await key('MediaFastForward');
  await key('MediaPause');
  await key('MediaPlay');
  await key('MediaPlayPause');
  for (const command of [{ type: 'seekBy', value: -10000 }, { type: 'seekBy', value: 10000 }, { type: 'pause' }, { type: 'play' }]) {
    await expect.poll(commands).toContainEqual(expect.objectContaining({ generation, ...command }));
  }
  await page.keyboard.press('Escape');
  await page.getByRole('link', { name: 'Movies', exact: true }).click();
  await page.getByRole('button', { name: 'Authorized test movie', exact: true }).click();
  const favorite = page.getByRole('button', { name: 'Add Authorized test movie to favourites' });
  await favorite.focus();
  await key('ColorF2Yellow');
  const selectedFavorite = page.getByRole('button', { name: 'Remove Authorized test movie from favourites' });
  await expect(selectedFavorite).toBeVisible();
  await selectedFavorite.focus();
  await key('ColorF1Green');
  await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests.some((r: any) =>
    r.method === 'PUT' && r.path?.startsWith('/api/v1/watch') && r.body?.kind === 'movie' && r.body?.watched === true))).toBe(true);
  await expect(page.getByRole('button', { name: 'Mark movie unwatched' })).toBeVisible();
  await selectedFavorite.focus();
  await key('ColorF3Blue');
  await expect(page.getByRole('dialog', { name: 'Authorized test movie' })).toBeVisible();
  await key('ColorF2Yellow'); // must not change the favorite behind the modal
  await page.keyboard.press('Escape');
  await expect(page.getByRole('button', { name: 'Remove Authorized test movie from favourites' })).toBeVisible();
});

test('sidebar shows actual server version and refreshes it after reconnect', async ({ page }) => {
  await page.goto('/');
  const badge = page.locator('.connection');
  const connect = async () => {
    await expect.poll(() => page.evaluate(() => (window as any).a3Test.requests.some((r: any) => r.type === 'events'))).toBe(true);
    await page.evaluate(() => (window as any).a3Test.event('resync'));
    await expect(badge.getByText('Server connected', { exact: true })).toBeVisible();
  };
  await connect();
  await expect(badge.locator('.server-version')).toHaveText('v1.2.3');
  await page.evaluate(() => {
    (window as any).a3Test.event('offline');
    localStorage.setItem('test-server-version', '1.2.4');
  });
  await expect(badge.getByText('Server offline', { exact: true })).toBeVisible();
  await expect(badge.locator('.server-version')).toHaveCount(0);
  await page.evaluate(() => (window as any).a3Test.event('resync'));
  await expect(badge.locator('.server-version')).toHaveText('v1.2.4');
  await page.evaluate(() => localStorage.setItem('test-server-version', 'legacy'));
  await page.reload();
  await connect();
  await expect(badge.locator('.server-version')).toHaveCount(0);
});

test('watch history requests one server-side page and filters on the server', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('test-history-pages','1'));
  await page.goto('/');
  await page.getByRole('link',{name:'Watch History',exact:true}).click();
  const rows=page.locator('[data-browse-pane="library"] .row-main');
  await expect(rows).toHaveCount(50);
  await expect(rows.first()).toContainText('History 0');
  await page.getByRole('button',{name:'Next page',exact:true}).click();
  await expect(rows.first()).toContainText('History 50');
  await expect(rows).toHaveCount(50);
  await page.getByRole('button',{name:'Next page',exact:true}).click();
  await expect(rows.first()).toContainText('History 100');
  await expect(rows).toHaveCount(20);
  await expect(page.getByRole('button',{name:'Next page',exact:true})).toBeDisabled();
  await page.getByRole('button',{name:'Previous page',exact:true}).click();
  await expect(rows.first()).toContainText('History 50');
  await page.getByRole('button',{name:'Live TV',exact:true}).click();
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText('History 0');
});

test('Continue Watching renders show artwork through Android artwork endpoint', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-resume-series', '1'));
  await page.route('**/artwork?*', async route => {
    const requested = new URL(route.request().url());
    expect(requested.searchParams.get('grant')).toBe('grant');
    await route.fulfill({ contentType: 'image/png', body: Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a8XcAAAAASUVORK5CYII=', 'base64') });
  });
  await page.goto('/');
  const showCard = page.getByRole('region', { name: 'Continue Watching' })
    .getByRole('button', { name: /Authorized test series/ });
  const img = showCard.locator('img.thumbnail');
  await expect(img).toHaveAttribute('src', /url=https%3A%2F%2Fmedia\.example\.test%2Fseries\.png/);
  await expect(img).toHaveClass(/is-loaded/);
  await expect.poll(() => img.evaluate((el: HTMLImageElement) => el.naturalWidth)).toBe(1);
});

test('YouTube playlist tabs support remote navigation, favourites and repeated videos', async ({page}) => {
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.connectYouTube());
  await page.getByRole('link',{name:'YouTube',exact:true}).click();
  const panel = page.locator('.youtube-subscriptions');
  await panel.getByRole('button',{name:'All subscriptions'}).focus();
  await page.keyboard.press('ArrowUp');
  await expect(panel.getByRole('button',{name:'Subscriptions',exact:true})).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(panel.getByRole('button',{name:'Playlists',exact:true})).toHaveAttribute('aria-pressed','true');
  await page.keyboard.press('ArrowDown');
  await expect(panel.getByRole('button',{name:'All playlists'})).toBeFocused();
  const results = page.locator('.youtube-feed');
  await expect(results.locator('.card-link')).toHaveCount(2);
  await results.getByRole('button',{name:/My lectures/}).click();
  await expect(results.locator('.card-link')).toHaveCount(2);
  await expect(results.locator('.card-link').first()).toBeFocused();
  await expect(results.locator('.card-link').first()).toContainText('1. Test YouTube upload');
  await page.evaluate(() => window.mediaHubRemoteKey?.('ColorF2Yellow'));
  await expect(results.getByRole('button',{name:'Remove playlist from favourites'})).toBeVisible();
  await panel.getByRole('button',{name:'Favourites'}).click();
  await expect(results.locator('.card-link')).toHaveCount(1);
  await page.getByRole('button',{name:'List view'}).click();
  await results.getByRole('button',{name:/My lectures/}).click();
  await expect(results.locator('.row-main')).toHaveCount(2);
  await panel.getByRole('button',{name:'Subscriptions',exact:true}).click();
  await expect(panel.getByRole('button',{name:'All subscriptions'})).toHaveAttribute('aria-pressed','true');
});

for (const [source, flag, expected] of [
  ['Authorized test movie', 'test-resume-series', 'Authorized test series · Episode 1'],
  ['Authorized test movie', '', 'Next test episode'],
  ['Next test episode', 'test-watch-next-two', 'Following test episode'],
  ['Next test episode', '', 'Test YouTube upload'],
] as const) {
  test(`completion of ${source} focuses ${expected} on Home`, async ({page}) => {
    if (flag) await page.addInitScript(key => localStorage.setItem(key, '1'), flag);
    await page.goto('/');
    await page.evaluate(() => (window as any).a3Test.connectYouTube());
    await page.getByRole('button', { name: source, exact: true }).click();
    await page.waitForFunction(() => (window as any).a3Test.commands.some((c: PlayerCommand) => c.type === 'load'));
    await page.evaluate(() => {
      const tv = (window as any).a3Test;
      const load = tv.commands.find((c: PlayerCommand) => c.type === 'load');
      tv.emit(load.generation, {status:'ended', positionMs:100000});
    });
    await expect(page.getByRole('button', { name: expected, exact: true })).toBeFocused();
    await expect(page.locator('.home .card-link:focus')).toHaveCSS('outline-style', 'solid');
    await expect(page.locator('.player')).toHaveCount(0);
    if (flag === 'test-watch-next-two') await expect(page.getByRole('button', {name:'Different show'})).toBeVisible();
    expect(await page.evaluate(() => (window as any).a3Test.requests)).toContainEqual(
      expect.objectContaining({method:'DELETE', path:'/api/v1/playback/7'}));
  });
}

test('return from YouTube follows playlist entries including repeated videos, then falls back', async ({page}) => {
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.connectYouTube());
  await page.getByRole('link',{name:'YouTube',exact:true}).click();
  await page.getByRole('button',{name:'Playlists',exact:true}).click();
  await page.locator('.youtube-feed').getByRole('button',{name:/My lectures/}).click();
  const next = page.getByRole('region', {name:'Watch Next'});
  for (const [index, expected] of ['Test YouTube upload', 'Next test episode'].entries()) {
    await (index ? next.getByRole('button',{name: 'Test YouTube upload'}) : page.locator('.youtube-feed .card-link').first()).click();
    await page.evaluate(() => {
      window.dispatchEvent(new Event('blur'));
      window.dispatchEvent(new Event('focus'));
    });
    await expect(next.getByRole('button', {name:expected})).toBeFocused();
    await expect(next.locator('.card-link:focus')).toHaveCSS('outline-style', 'solid');
  }
});

test('return from a subscription focuses its next upload ahead of other shows', async ({page}) => {
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.connectYouTube(false));
  await page.getByRole('link',{name:'YouTube',exact:true}).click();
  await page.locator('.youtube-feed .card-link').first().click();
  await page.evaluate(() => {
    window.dispatchEvent(new Event('blur'));
    window.dispatchEvent(new Event('focus'));
  });
  await expect(page.getByRole('region', {name:'Watch Next'}).getByRole('button', {name:'Newer upload'})).toBeFocused();
});

test('Watch History and Favourites combine YouTube and IPTV in All tab and Favourites sorts A-Z, Z-A, and updated asc/desc', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('test-history-mixed', '1'));
  await page.goto('/');
  await page.evaluate(() => (window as any).a3Test.connectYouTube());
  await page.getByRole('link', { name: 'YouTube', exact: true }).click();
  await page.getByRole('button', { name: 'Test YouTube channel', exact: true }).click();
  await page.getByRole('button', { name: 'Add channel to favourites', exact: true }).click();
  await page.getByRole('button', { name: 'Mark latest watched', exact: true }).click();

  await page.getByRole('link', { name: 'Watch History', exact: true }).click();
  const pane = page.locator('[data-browse-pane="library"]');
  await expect(pane.getByRole('heading', { name: 'YouTube' })).toHaveCount(0);
  await expect(pane.getByRole('region', { name: 'YouTube results' })).toHaveCount(0);
  await expect(pane.locator('.rows')).toHaveCount(1);
  // Ordered by timestamp desc: channel (1767300000), YouTube video (1767225600), movie (1767200000).
  const historyTitles = () => pane.locator('.row-main strong').allTextContents();
  await expect.poll(historyTitles).toEqual(['Authorized test channel', 'Test YouTube upload', 'Authorized test movie']);

  await page.getByRole('link', { name: 'Favourites', exact: true }).click();
  await expect(pane.getByRole('heading', { name: 'YouTube' })).toHaveCount(0);
  await expect(pane.getByRole('region', { name: 'YouTube results' })).toHaveCount(0);
  await expect(pane.locator('.rows')).toHaveCount(1);
  // Movie: "Authorized test movie" (updated 1767300000), Live: "Authorized test channel" (1767100000), YouTube: "Test YouTube channel" (1767225600)
  const titles = () => pane.locator('.row-main strong').allTextContents();
  await expect.poll(titles).toEqual(['Authorized test channel', 'Authorized test movie', 'Test YouTube channel']);

  const topSort = page.locator('.heading .tools').getByRole('button', { name: /^Sort:/ });
  await expect(topSort).toBeVisible();
  await topSort.click();
  await page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Reverse alphabetical (Z–A)' }).click();
  await expect.poll(titles).toEqual(['Test YouTube channel', 'Authorized test movie', 'Authorized test channel']);

  await topSort.click();
  await page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Last update (newest first)' }).click();
  await expect.poll(titles).toEqual(['Authorized test movie', 'Test YouTube channel', 'Authorized test channel']);

  await topSort.click();
  await page.getByRole('dialog', { name: 'Sort titles' }).getByRole('button', { name: 'Last update (oldest first)' }).click();
  await expect.poll(titles).toEqual(['Authorized test channel', 'Test YouTube channel', 'Authorized test movie']);
});

test('Local Library manager creates a category and starts a local movie',async({page})=>{
  await page.addInitScript(()=>{localStorage.setItem('test-local-library','manage');localStorage.setItem('test-category-manager','yes');});
  await page.goto('/');
  await page.getByRole('link',{name:'Settings',exact:true}).click();
  const click=(name:string)=>page.getByRole('button',{name,exact:true}).click({timeout:5000});
  await click('Local Library');
  await click('Add category');
  await page.getByLabel('Name',{exact:true}).fill('Personal Tamil');
  await click('Browse folders');
  await click('cinema');
  await click('Use this folder');
  await click('Save');
  await click('Open in Movies');
  await page.getByText('North Pier',{exact:true}).first().click({timeout:5000});
  await expect(page.getByText('Harbor story.')).toBeVisible();
  await click('Play');
  await expect.poll(()=>page.evaluate(()=>(window as any).a3Test.requests)).toContainEqual(expect.objectContaining({method:'POST',path:'/api/v1/playback',body:{kind:'movie',id:'local-film',source:'local'}}));
});
