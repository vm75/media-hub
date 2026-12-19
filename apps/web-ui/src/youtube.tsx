import { isDirectionalSelection } from './navigation';
import { useState } from 'react';
import { Heart, ListVideo, Smartphone } from 'lucide-react';
import { subscriptions, videos } from './catalog';
import { useCards } from './library';
import { matches, useSession } from './session';
import { toggle } from './store';
import { Button, Empty, Filter, Heading, Tabs } from './ui';

export function YouTube() {
  const { route, go, state, profile, updateProfile, setModal } = useSession();
  const card = useCards();
  const channel = route[1] === 'Favorites' ? 'Favourites' : route[1] ?? '';
  const [text, setText] = useState('');
  const [filter, setFilter] = useState('All videos');
  const [oldest, setOldest] = useState(false);
  const [pageSize, setPageSize] = useState(6);
  const channelActive = channel && channel !== 'Favourites';
  const filtered = videos.filter(item => matches(item.title, text) &&
    (!channel || (channel === 'Favourites' ? profile.favorites.includes(item.id) || profile.channelFavorites.includes(item.category) : item.category === channel)) &&
    (filter === 'All videos' || (filter === 'Unwatched' ? !profile.progress[item.id] : filter === 'Watched' ? profile.progress[item.id] >= 1 : profile.progress[item.id] > 0 && profile.progress[item.id] < 1)));
  if (oldest) filtered.reverse();
  return <><Heading title="YouTube"><Filter label="Filter videos..." value={text} change={setText} /><Button onClick={() => go('pair')}>Link with TV code</Button><Button onClick={() => go('settings/YouTube')}>Account</Button></Heading>
    {!state.google ? <section className="panel connection-empty"><h2>Connect YouTube</h2><p>Sign in with one Google account to load your subscriptions.</p><Button primary onClick={() => setModal({ type: 'google' })}>Connect Google</Button></section> :
      <div className="youtube-layout"><aside className="panel subscriptions"><h3>Subscriptions (42)</h3>
        <small>Unwatched videos</small>
        {['', 'Favourites', ...subscriptions].map(name => <Button selectOnFocus aria-pressed={channel === name} primary={channel === name} key={name} onClick={() => { setFilter('All videos'); setPageSize(6); go(name ? `youtube/${name}` : 'youtube', isDirectionalSelection()); }}>
          <span className="monogram">{!name ? <ListVideo /> : name === 'Favourites' ? <Heart /> : name[0]}</span><strong>{name || 'All subscriptions'}</strong><small>{name ? ({ Favourites: 8, Veritasium: 3, 'Technology Connections': 2, 'Linus Tech Tips': 5, 'Marques Brownlee': 1, '3Blue1Brown': 1, 'Smarter Every Day': 2, Computerphile: 4, 'Tom Scott': 0 } as Record<string, number>)[name] : 42}</small>
        </Button>)}</aside>
        <section className="youtube-feed"><div className="feed-title">
          {channelActive && <span className="avatar">{channel[0]}</span>}<div><h2>{channel || 'All subscriptions'}</h2><small>{channelActive ? 'Subscribed · 3 unwatched videos' : channel ? 'Favourite videos and channels' : '42 channels · newest uploads first'}</small></div>
          {channelActive && <Button tabIndex={-1} aria-pressed={profile.channelFavorites.includes(channel)} onClick={() => updateProfile(current => ({ ...current, channelFavorites: toggle(current.channelFavorites, channel) }))}><Heart fill="currentColor" />{profile.channelFavorites.includes(channel) ? 'Favourited' : 'Favourite'}</Button>}
        </div><div className="feed-controls"><Tabs options={['All videos', 'Unwatched', channelActive ? 'Watched' : 'In progress']} value={filter} change={setFilter} />
          <select aria-label="Sort videos" value={oldest ? 'old' : 'new'} onChange={event => setOldest(event.target.value === 'old')}><option value="new">Newest first</option><option value="old">Oldest first</option></select>
        </div>
        {filtered.length ? <div className="video-grid">{filtered.slice(0, pageSize).map(item => card(item, { favorite: true, caption: `${item.category} · ${item.meta}` }))}</div> : <Empty />}
        {filtered.length > pageSize && <div className="show-more"><Button onClick={() => setPageSize(pageSize + 6)}>Show more videos</Button></div>}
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
