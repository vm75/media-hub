import { useState, type FormEvent, type ReactNode } from 'react';
import { Edit3, FolderOpen, MoreHorizontal, RefreshCw, Trash2 } from 'lucide-react';
import { getMedia, groups, sections, type Section } from './catalog';
import { matches, type Modal, useSession } from './session';
import { emptyProfile, toggle, type DownloadStatus, type LibraryMediaType, type Portal } from './store';
import { Button, Dialog, DownloadGlyph, RecordGlyph, StopRecordingGlyph, Empty, Filter, Heading, IconButton, MaterialIcon, Meter, Row, Tabs } from './ui';

export function ManageCategories() {
  const { profile, updateProfile } = useSession();
  const [section, setSection] = useState<Section>('Live TV');
  const [text, setText] = useState('');
  const group = groups[section];
  const names = section === 'Live TV' ? ['News', 'Sports', 'Adult', 'Religion', 'Shopping', ...group.values.slice(2).map(([name]) => name)] : [...group.values, ...group.extra].map(([name]) => name);
  return <div className="list-page category-page"><Heading title="Manage Categories" subtitle="Show or hide categories from navigation and search." />
    <Tabs options={sections} value={section} change={value => setSection(value as Section)} /><Filter label="Filter categories..." value={text} change={setText} />
    <div className="rows">{[group.all, 'Favorites', ...names].filter(name => matches(name, text) && (section !== 'Live TV' || name !== 'Adult' || profile.adultUnlocked)).map(name => {
      const fixed = name === group.all || name === 'Favorites';
      const visible = !profile.excluded[section].includes(name);
      return <Row key={name} title={name} detail={name === group.all ? 'Always shown' : visible ? 'Visible' : 'Excluded'} trailing={
        <button disabled={fixed} className="category-check" aria-label={`Show ${name}`} aria-pressed={visible} onClick={() => updateProfile(current => ({ ...current, excluded: { ...current.excluded, [section]: toggle(current.excluded[section], name) } }))}><MaterialIcon name={visible ? 'check_box' : 'check_box_outline_blank'} /></button>
      } />;
    })}</div>
  </div>;
}

function ManagementHeading({ title, subtitle, children }: { title: string; subtitle: string; children?: ReactNode }) {
  return <header className="management-heading"><div><h2>{title}</h2><p className="muted">{subtitle}</p></div>{children && <div className="tools">{children}</div>}</header>;
}

export function Profiles() {
  const { state, setModal, setState } = useSession();
  return <div className="list-page"><ManagementHeading title="Profile Management" subtitle="Manage IPTV profiles, favorites and history per profile."><Button primary onClick={() => setModal({ type: 'profile' })}>+ Add Profile</Button></ManagementHeading>
    <div className="rows">{state.profiles.map((profile, index) => <Row key={index} title={profile.name} open={() => setState(current => ({ ...current, active: index, profiles: current.profiles.map(entry => ({ ...entry, adultUnlocked: false })) }))} detail={index === state.active ? 'Active' : 'Switch profile'}
      trailing={<IconButton label={`Edit ${profile.name}`} onClick={() => setModal({ type: 'profile', index })}><Edit3 /></IconButton>} />)}</div>
  </div>;
}

const homeColorPresets = [
  ['#3b82f6', 'Electric Blue'],
  ['#60a5fa', 'Sky Blue'],
  ['#a855f7', 'Vibrant Purple'],
  ['#8b5cf6', 'Cool Violet'],
  ['#c084fc', 'Bright Orchid'],
  ['#e2e8f0', 'Monochrome Ice'],
  ['#f97316', 'Bright Orange'],
] as const;

function Appearance() {
  const { state, setState } = useSession();
  const color = state.homeColor ?? '#3b82f6';
  const setColor = (homeColor: string) => setState(current => ({ ...current, homeColor }));
  return <div className="list-page">
    <ManagementHeading title="Appearance" subtitle="Preview the Home and brand accent color in this mockup.">
      <Button onClick={() => setColor('#3b82f6')}>Reset</Button>
    </ManagementHeading>
    <div className="panel portal appearance-box">
      <div>
        <h3>Home / brand color</h3>
        <p className="muted">Applies to the Media Hub logo badge, profile avatar, and Home highlights ({color}).</p>
      </div>
      <label className="color-input-label">Custom
        <input type="color" aria-label="Pick custom home color" value={color} onChange={event => setColor(event.target.value)} />
      </label>
    </div>
    <div className="color-presets">
      {homeColorPresets.map(([hex, label]) => (
        <Button key={hex} primary={color === hex} aria-pressed={color === hex} onClick={() => setColor(hex)}>
          <span className="color-swatch" style={{ backgroundColor: hex }} aria-hidden="true" />
          <span>{label}</span>
          <small>{hex}</small>
        </Button>
      ))}
    </div>
  </div>;
}

const settingsTabs = ['Portal Management', 'Profile Management', 'Local Library', 'YouTube', 'Appearance', 'Remote control'] as const;
export function SettingsPage() {
  const { route, go, state, setState, setModal } = useSession();
  const requested = route[0] === 'profiles' ? 'Profile Management' : route[0] === 'portals' ? 'Portal Management' : route[1];
  const tab = settingsTabs.find(name => name === requested) ?? settingsTabs[0];
  return <><Heading title="Settings" /><div className="settings-layout">
    <aside className="panel settings-nav" aria-label="Settings sections">{settingsTabs.map(name => <Button selectOnFocus primary={tab === name} aria-pressed={tab === name} key={name} onClick={() => { if (tab !== name) go(`settings/${name}`); }}>{name}</Button>)}</aside>
    <section className="panel settings-main">
      {tab === 'Portal Management' && <Portals />}
      {tab === 'Profile Management' && <Profiles />}
      {tab === 'Local Library' && <LocalLibrary />}
      {tab === 'Appearance' && <Appearance />}
      {tab === 'Remote control' && <RemoteControlPreview />}
      {tab === 'YouTube' && <><h2>YouTube</h2><p className="muted">One Google account for YouTube subscriptions on this server.</p><div className="account-box"><span className="avatar">G</span><div><strong>Google account</strong><small>{state.google ? 'viewer@example.com' : 'No account connected'}</small><small className={state.google ? 'good' : 'muted'}><MaterialIcon name="circle" className="status-dot" />{state.google ? 'Connected' : 'Disconnected'}</small></div>
        <Button onClick={() => state.google ? setState(current => ({ ...current, google: false })) : setModal({ type: 'google' })}>{state.google ? 'Disconnect' : 'Connect Google'}</Button></div>
        <Button onClick={() => go('pair')}>Link with TV code</Button>
        <p className="muted">Playback and resume are handled by the external YouTube app. Media Player marks a video watched when launched, not when playback finishes.</p>
        <p className="footnote">Google credentials are encrypted on the server. No YouTube playback history is retrieved. Disconnect removes authorization for this profile only. To revoke Google access for the application across profiles, manage access at security.google.com/settings/security/permissions. YouTube Terms: youtube.com/t/terms. Google Privacy Policy: policies.google.com/privacy.</p></>}
    </section>
  </div></>;
}

export function Portals() {
  const { state, setState, setModal } = useSession();
  const [menu, setMenu] = useState(-1);
  const [deleting, setDeleting] = useState<Portal | null>(null);
  function removePortal(portal: Portal) {
    const index = state.portals.indexOf(portal);
    if (index < 0) return;
    setState(current => {
      const portals = current.portals.filter((_, row) => row !== index);
      const active = current.portal === index ? (portals.length ? 0 : -1)
        : current.portal > index ? current.portal - 1 : current.portal;
      return { ...current, portals, portal: active };
    });
    setDeleting(null);
  }
  return <div className="list-page"><ManagementHeading title="Portal Management" subtitle="Manage IPTV portals (Stalker / Ministra)."><Button primary onClick={() => setModal({ type: 'portal' })}>+ Add Portal</Button></ManagementHeading>
    <div className="portal-list">{state.portals.map((portal, index) => <div className="panel portal" key={index}>
      <div><h3>{portal.name}</h3><p className="muted">{portal.url}</p><small className={state.portal === index ? 'good' : 'muted'}><MaterialIcon name="circle" className="status-dot" />{state.portal === index ? 'Connected' : 'Disconnected'}</small></div>
      <div className="tools">{menu === index && <><Button onClick={() => { setState(current => ({ ...current, portal: current.portal === index ? -1 : index })); setMenu(-1); }}>{state.portal === index ? 'Disconnect' : 'Connect'}</Button><Button onClick={() => { setMenu(-1); setDeleting(portal); }}>Delete</Button></>}
        <IconButton label={`Edit ${portal.name}`} onClick={() => setModal({ type: 'portal', index })}><Edit3 /></IconButton>
        <IconButton label={`Actions for ${portal.name}`} onClick={() => setMenu(menu === index ? -1 : index)}><MoreHorizontal /></IconButton></div>
    </div>)}</div>
    <PortalCredentials />
    {deleting && <Dialog title="Delete portal?" close={() => setDeleting(null)}>
      <p>Delete {deleting.name}? Its saved portal settings will be removed from this mockup.</p>
      <footer><Button onClick={() => setDeleting(null)}>Cancel</Button><Button primary onClick={() => removePortal(deleting)}>Delete portal</Button></footer>
    </Dialog>}
  </div>;
}

const demoParentalPin = '1234';
const demoClientToken = 'demo-token';

function PortalCredentials() {
  const { state, setState } = useSession();
  const [editing, setEditing] = useState<'password' | 'PIN' | null>(null);
  const [value, setValue] = useState('');
  const [confirm, setConfirm] = useState('');
  const [token, setToken] = useState('');
  const [tokenError, setTokenError] = useState(false);
  const [notice, setNotice] = useState('');
  const isPin = editing === 'PIN';
  const passwordLength = new TextEncoder().encode(value).length;
  const valid = value === confirm && (isPin ? /^\d{4}$/.test(value) : passwordLength >= 12 && passwordLength <= 256);

  function open(credential: 'password' | 'PIN') {
    setNotice('');
    setToken('');
    setTokenError(false);
    setValue('');
    setConfirm('');
    setEditing(credential);
  }

  function save(event: FormEvent) {
    event.preventDefault();
    if (!editing || !valid) return;
    if (token !== demoClientToken) {
      setTokenError(true);
      return;
    }
    if (isPin) setState(current => ({
      ...current,
      parentalPin: value,
      profiles: current.profiles.map(profile => ({
        ...profile,
        adultUnlocked: false,
      })),
    }));
    setNotice(isPin ? 'PIN saved. Adult channels are locked for all profiles.' : 'Demo password reset.');
    setEditing(null);
    setToken('');
    setValue('');
    setConfirm('');
  }

  return <div className="portal-credentials">
    <section className="panel portal">
      <div><h3>Client password</h3><p className="muted">Shared by profiles on this connection.</p>
        <small>Password configured</small></div>
      <Button onClick={() => open('password')}>Reset password</Button>
    </section>
    <section className="panel portal">
      <div><h3>Parental PIN</h3><p className="muted">One PIN for all profiles and portal connections on this server.</p>
        <small>PIN configured</small></div>
      <Button onClick={() => open('PIN')}>Reset PIN</Button>
    </section>
    {notice && <p role="status">{notice}</p>}
    {editing && <Dialog title={isPin ? 'Reset PIN' : 'Reset password'} close={() => setEditing(null)}>
      <form className="editor" onSubmit={save}>
        <p className="muted">{isPin ? 'Choose a four-digit PIN. Saving locks adult channels for all profiles.' : 'Use a demo password to preview resetting the client password.'}</p>
        <label>Client token<input type="password" autoComplete="off" value={token}
          aria-describedby="demo-client-token" aria-invalid={tokenError}
          onChange={event => { setToken(event.target.value); setTokenError(false); }} /></label>
        <small id="demo-client-token">Demo token: {demoClientToken}</small>
        {tokenError && <p role="alert">Incorrect client token.</p>}
        <label>New {editing}<input type="password" autoComplete="new-password" inputMode={isPin ? 'numeric' : undefined}
          maxLength={isPin ? 4 : 256} value={value} onChange={event => setValue(isPin ? event.target.value.replace(/\D/g, '') : event.target.value)} /></label>
        {!isPin && <small>12–256 UTF-8 bytes</small>}
        <label>Confirm {editing}<input type="password" autoComplete="new-password" inputMode={isPin ? 'numeric' : undefined}
          maxLength={isPin ? 4 : 256} value={confirm} onChange={event => setConfirm(isPin ? event.target.value.replace(/\D/g, '') : event.target.value)} /></label>
        {confirm && value !== confirm && <p role="alert">{isPin ? 'PINs' : 'Passwords'} do not match.</p>}
        <footer><Button onClick={() => setEditing(null)}>Cancel</Button><Button primary type="submit" disabled={!valid || !token}>Save {editing}</Button></footer>
      </form>
    </Dialog>}
  </div>;
}

function LocalLibrary() {
  const { state, setState } = useSession();
  const [path, setPath] = useState('');
  const [mediaType, setMediaType] = useState<LibraryMediaType>('Movies');
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<string | null>(null);
  const add = (event: FormEvent) => {
    event.preventDefault();
    const folder = path.trim();
    if (!folder || state.libraryFolders.some(entry => entry.path === folder)) return;
    setState(current => ({ ...current, libraryFolders: [...current.libraryFolders, { path: folder, scanned: null, mediaType }] }));
    setPath('');
    setAdding(false);
  };
  const scan = (folder?: string) => {
    const scanned = new Date().toLocaleString();
    setState(current => ({ ...current, libraryFolders: current.libraryFolders.map(entry => !folder || entry.path === folder ? { ...entry, scanned } : entry) }));
  };
  return <div className="list-page local-library">
    <ManagementHeading title="Local Library" subtitle="Manage media folders on the server.">
      <Button primary onClick={() => { setMediaType('Movies'); setAdding(true); }}>+ Add Folder</Button>
      <Button disabled={!state.libraryFolders.length} onClick={() => scan()}><RefreshCw size={16} /> Scan all</Button>
    </ManagementHeading>
    {adding && <Dialog title="Add library folder" close={() => { setAdding(false); setPath(''); }}>
      <form className="editor" onSubmit={add}>
        <label>Folder path<input required placeholder="/media/movies" value={path} onChange={event => setPath(event.target.value)} /></label>
        <label>Media type<select value={mediaType} onChange={event => setMediaType(event.target.value as LibraryMediaType)}>
          <option>Movies</option><option>TV Shows</option>
        </select></label>
        <p className="muted">Enter a folder path on the media server.</p>
        {state.libraryFolders.some(entry => entry.path === path.trim()) && <p role="alert">This folder is already in the library.</p>}
        <footer><Button onClick={() => { setAdding(false); setPath(''); }}>Cancel</Button><Button primary type="submit" disabled={!path.trim() || state.libraryFolders.some(entry => entry.path === path.trim())}>Add Folder</Button></footer>
      </form>
    </Dialog>}
    <div className="portal-list">{state.libraryFolders.length ? state.libraryFolders.map(folder => <div className="panel portal library-folder" key={folder.path}>
      <div><h3><FolderOpen size={20} /> {folder.path}</h3><p className="muted">{folder.scanned ? `Last scanned: ${folder.scanned}` : 'Not scanned yet'}</p></div>
      <div className="tools"><select aria-label={`Media type for ${folder.path}`} value={folder.mediaType ?? (folder.path === '/media/tv' ? 'TV Shows' : 'Movies')}
        onChange={event => {
          const nextType = event.target.value as LibraryMediaType;
          setState(current => ({ ...current, libraryFolders: current.libraryFolders.map(entry =>
            entry.path === folder.path ? { ...entry, mediaType: nextType, scanned: null } : entry) }));
        }}>
        <option>Movies</option><option>TV Shows</option>
      </select><Button onClick={() => scan(folder.path)}><RefreshCw size={16} /> Scan</Button><IconButton label={`Remove ${folder.path}`} onClick={() => setRemoving(folder.path)}><Trash2 /></IconButton></div>
    </div>) : <Empty>No library folders configured</Empty>}</div>
    <p className="footnote">Folder scanning is simulated in this mockup. Removing a source does not delete media files.</p>
    {removing !== null && <Dialog title="Remove library folder" close={() => setRemoving(null)}>
      <p>Remove {removing} from the library? Media files will not be deleted.</p>
      <footer><Button onClick={() => setRemoving(null)}>Cancel</Button><Button primary onClick={() => { setState(current => ({ ...current, libraryFolders: current.libraryFolders.filter(folder => folder.path !== removing) })); setRemoving(null); }}>Remove folder</Button></footer>
    </Dialog>}
  </div>;
}

const statusTabs = ['All', 'Active', 'Completed', 'Queued', 'Failed / paused'];
export function Downloads() {
  const { state, setState, start } = useSession();
  const [tab, setTab] = useState('All');
  const items = state.downloads.filter(item => tab === 'All' || (tab === 'Active' ? item.status === 'Downloading' : tab === 'Failed / paused' ? ['Failed', 'Paused'].includes(item.status) : item.status === tab));
  const next: Partial<Record<DownloadStatus, DownloadStatus>> = { Downloading: 'Paused', Failed: 'Downloading', Paused: 'Downloading' };
  return <div className="downloads-page"><Heading title="Downloads" subtitle="Downloads are saved on the media server and available on your devices." />
    <div className="panel storage"><header><strong>Server storage</strong><strong>240 GB free of 1 TB</strong></header><Meter value={.76} /><small>Server volume · Shared library</small></div>
    <Tabs options={statusTabs.map((name, index): [string, string] => [name, index === 4 ? name : `${name} (${state.downloads.filter(item => index === 0 || item.status === (index === 1 ? 'Downloading' : name)).length})`])} value={tab} change={setTab} />
    <div className="panel download-list">{items.length ? items.map(item => <div className="download-row" key={item.id}>
      <span className="download-icon">{item.id.startsWith('recording-') ? <RecordGlyph /> : <DownloadGlyph />}</span><div><strong>{getMedia(item.mediaId).title}</strong><small>{item.detail}</small></div>
      <div><span className="accent">{item.id.startsWith('recording-') && item.status === 'Downloading' ? 'Recording' : item.status}</span><Meter value={item.percent / 100} /><small>{item.size}</small></div>
      <div className="download-actions"><Button onClick={() => {
        if (item.status === 'Completed') { start(getMedia(item.mediaId)); return; }
        setState(current => ({ ...current, downloads: item.status === 'Queued' ? current.downloads.filter(entry => entry.id !== item.id) : current.downloads.map(entry => entry.id === item.id ? { ...entry, status: entry.id.startsWith('recording-') && item.status === 'Downloading' ? 'Completed' : next[item.status] ?? item.status } : entry) }));
      }}>{item.status === 'Downloading' ? item.id.startsWith('recording-') ? <><StopRecordingGlyph />Stop recording</> : <><MaterialIcon name="pause" />Pause</> : item.status === 'Completed' ? <><MaterialIcon name="play_arrow" />Play</> : item.status === 'Queued' ? <><MaterialIcon name="close" />Cancel</> : item.status === 'Failed' ? <><MaterialIcon name="refresh" />Retry</> : <><MaterialIcon name="play_arrow" />Resume</>}</Button>
      <IconButton label={`Delete ${getMedia(item.mediaId).title} download`} onClick={() => setState(current => ({ ...current, downloads: current.downloads.filter(entry => entry.id !== item.id) }))}><Trash2 /></IconButton></div>
    </div>) : <Empty>No downloads in this view</Empty>}</div>
  </div>;
}

const portalIdentityFields = [
  { key: 'serial', label: 'Serial number', pattern: '[A-Za-z0-9]{13}', hint: '13 letters or digits' },
  { key: 'deviceId', label: 'Device ID', pattern: '[A-Fa-f0-9]{64}', hint: '64 hexadecimal characters' },
  { key: 'deviceId2', label: 'Device ID 2' },
] as const;

const mag520Fields = [
  { key: 'signature', label: 'Signature' },
  { key: 'prehash', label: 'Prehash', pattern: '[A-Fa-f0-9]{40}', hint: '40 hexadecimal characters' },
  { key: 'hardwareVersion2', label: 'Hardware version 2' },
] as const;

const portalOverrides = [
  ['timezone', 'Timezone', 'Europe/Paris'],
  ['portalUserAgent', 'Portal user agent', 'Device default'],
  ['hardwareVersion', 'Hardware version', 'Device default'],
  ['imageVersion', 'Image version', 'Device default'],
  ['portalVersion', 'Portal version', 'Device default'],
  ['mediaUserAgent', 'Media user agent', 'Device default'],
] as const;

function PortalEditor({ index, close }: { index?: number; close: () => void }) {
  const { state, setState } = useSession();
  const [draft, setDraft] = useState<Portal>(() => index === undefined ? { name: '', url: '' } : state.portals[index]);
  const [error, setError] = useState('');
  const setField = (key: keyof Portal, value: string | boolean) => setDraft(current => ({ ...current, [key]: value }));
  const field = (
    key: Exclude<keyof Portal, 'mag520'>,
    label: string,
    options: { required?: boolean; pattern?: string; hint?: string; sensitive?: boolean; placeholder?: string; type?: string } = {},
  ) => <label key={key}>{label}<input value={draft[key] ?? ''} required={options.required}
    pattern={options.pattern} placeholder={options.placeholder} title={options.hint}
    type={options.sensitive ? 'password' : options.type ?? 'text'} autoComplete="off"
    onChange={event => setField(key, event.target.value)} />
    {options.hint && <small>{options.hint}</small>}</label>;

  function save(event: FormEvent) {
    event.preventDefault();
    const url = URL.parse(draft.url.trim());
    if (!url || !['https:', 'http:'].includes(url.protocol) || url.username || url.password || /[?#]/.test(draft.url)) {
      setError('Enter an HTTP or HTTPS portal URL without credentials, a query, or a fragment.');
      return;
    }
    if (!draft.name.trim()) {
      setError('Enter a portal name.');
      return;
    }
    if (draft.mag520 && [draft.deviceId2, draft.signature, draft.hardwareVersion2].some(value => !value?.trim())) {
      setError('Enter Device ID 2, Signature, and Hardware version 2.');
      return;
    }
    const portal = { ...draft, name: draft.name.trim(), url: draft.url.trim() };
    setState(current => ({ ...current, portals: index === undefined ? [...current.portals, portal]
      : current.portals.map((entry, i) => i === index ? portal : entry) }));
    close();
  }

  return <Dialog title={index === undefined ? 'Add portal' : 'Edit portal'} className="portal-editor" close={close}>
    <form className="editor" onSubmit={save}>
      <p className="muted">Use demo values. The mockup saves settings in this browser.</p>
      {field('name', 'Name', { required: true })}
      {field('url', 'Portal URL', { required: true, type: 'url', placeholder: 'https://portal.example/stalker_portal' })}
      <label>Device mode<select value={draft.mag520 ? 'mag520' : 'generic'} onChange={event => setField('mag520', event.target.value === 'mag520')}>
        <option value="generic">Generic Stalker</option><option value="mag520">MAG520 / STBEmu</option>
      </select></label>
      {field('mac', 'MAC address', { required: true, pattern: '[A-Fa-f0-9]{2}(:[A-Fa-f0-9]{2}){5}', placeholder: '02:00:00:00:00:01' })}
      <fieldset><legend>Device identity</legend>
        {portalIdentityFields.map(entry => field(entry.key, entry.label, {
          ...entry, required: !!draft.mag520, sensitive: true, pattern: draft.mag520 && 'pattern' in entry ? entry.pattern : undefined,
          hint: draft.mag520 && 'hint' in entry ? entry.hint : undefined,
        }))}
        {draft.mag520 && mag520Fields.map(entry => field(entry.key, entry.label, { ...entry, required: true, sensitive: true }))}
        {draft.mag520 && field('adid', 'ADID (optional)', { sensitive: true })}
      </fieldset>
      <details><summary>Advanced request settings</summary><div className="portal-overrides">
        {portalOverrides.map(([key, label, placeholder]) => field(key, label, { placeholder }))}
      </div></details>
      {error && <p role="alert">{error}</p>}
      <footer><Button onClick={close}>Cancel</Button><Button primary type="submit">Save</Button></footer>
    </form>
  </Dialog>;
}

export function ModalView({ modal }: { modal: Modal }) {
  const { profile, updateProfile, setModal, state, setState, download } = useSession();
  const [skip, setSkip] = useState(true);
  const [name, setName] = useState(modal.type === 'profile' && modal.index !== undefined ? state.profiles[modal.index].name : '');
  const adultWasEnabled = modal.type === 'profile' && modal.index !== undefined && !!state.profiles[modal.index].adultUnlocked;
  const [adultEnabled, setAdultEnabled] = useState(adultWasEnabled);
  const [adultPin, setAdultPin] = useState('');
  const [adultPinError, setAdultPinError] = useState(false);
  const close = () => setModal(null);
  const footer = (label: string, action: () => void) => <footer><Button onClick={close}>Cancel</Button><Button primary onClick={action}>{label}</Button></footer>;
  if (modal.type === 'categories') {
    const { section } = modal;
    const group = groups[section];
    const names = [...group.values, ...group.extra].map(([value]) => value).filter(value => section !== 'Live TV' || value !== 'Adult' || profile.adultUnlocked).sort((a,b) => a.localeCompare(b));
    return <Dialog title="Edit categories" className="category-dialog" close={close}>
      <p className="muted">{section === 'TV Series' ? 'TV Shows' : section} · Choose which categories appear in browsing and search.</p>
      <div className="checkbox-list">{names.map(value => {
        const hidden = profile.excluded[section].includes(value);
        return <div key={value}><label><input type="checkbox" checked={!hidden} onChange={() => updateProfile(current => ({ ...current, excluded: { ...current.excluded, [section]: toggle(current.excluded[section], value) } }))} />{value}<small className={hidden ? 'muted' : 'good'}>{hidden ? 'Excluded' : 'Visible'}</small></label></div>;
      })}</div>
      <footer><Button primary onClick={close}>Done</Button></footer>
    </Dialog>;
  }
  if (modal.type === 'download') {
    const item = getMedia(modal.id);
    const series = modal.scope === 'series';
    const episodeTotal = Number.parseInt(item.meta) || 1;
    return <Dialog title={series ? 'Download series' : 'Download season'} className="download-dialog" close={close}>
      <h3>{item.title}{series ? '' : ` · Season ${modal.season}`}</h3><p className="muted">{series ? `${episodeTotal} seasons · Estimated 142 GB` : `${modal.season! % 2 ? 8 : 9} episodes · Estimated 14.2 GB`}</p>
      <div className="dialog-box"><label><input type="checkbox" checked={skip} onChange={event => setSkip(event.target.checked)} /> Skip episodes already downloaded</label><p className="muted">Save to media server · Shared library</p></div>
      <p className="muted">Downloads continue even when this client is closed.</p>
      {footer('Start download', () => { download(item, series ? `${item.id}-series` : `${item.id}-s${modal.season}`, series ? `Series · ${episodeTotal} seasons${skip ? '' : ' · Redownload all'}` : `Season ${modal.season} · ${modal.season! % 2 ? 8 : 9} episodes${skip ? '' : ' · Redownload all'}`); close(); })}
    </Dialog>;
  }
  if (modal.type === 'google') return <Dialog title="Connect YouTube" className="google-dialog" close={close}>
    <p>Sign in with one Google account to load your subscriptions.</p><p className="muted">Your watch progress and favorites are stored by Media Player.<br />Google sign-in opens in your browser or on your phone.</p>
    <div className="dialog-box"><strong>Read YouTube subscriptions and video information</strong><small>No Google password is entered in Media Player.</small></div>
    {footer('Connect Google', () => { setState(current => ({ ...current, google: true })); close(); })}
  </Dialog>;
  if (modal.type === 'portal') return <PortalEditor index={modal.index} close={close} />;
  const index = modal.index;
  const editing = index !== undefined;
  function submit(event: FormEvent) {
    event.preventDefault();
    if (!name.trim()) return;
    if (adultEnabled && !adultWasEnabled && adultPin !== (state.parentalPin ?? demoParentalPin)) {
      setAdultPinError(true);
      return;
    }
    setState(current => {
      const entry = index === undefined ? emptyProfile(name.trim()) : current.profiles[index];
      const next = {
        ...entry,
        name: name.trim(),
        adultUnlocked: adultEnabled,
      };
      return { ...current, profiles: index === undefined ? [...current.profiles, next] : current.profiles.map((profile, i) => i === index ? next : profile) };
    });
    close();
  }
  return <Dialog title={`${editing ? 'Edit' : 'Add'} profile`} close={close}>
    <form className="editor" onSubmit={submit}><label>Profile name<input required value={name} onChange={event => setName(event.target.value)} /></label>
      <label className="editor-checkbox"><input type="checkbox" checked={adultEnabled} onChange={event => {
        setAdultEnabled(event.target.checked);
        setAdultPin('');
        setAdultPinError(false);
      }} />Enable adult channels</label>
      {adultEnabled && !adultWasEnabled && <>
        <label>Parental PIN<input type="password" inputMode="numeric" autoComplete="off" maxLength={4}
          aria-describedby={state.parentalPin === undefined ? 'demo-parental-pin' : undefined} aria-invalid={adultPinError} value={adultPin}
          onChange={event => { setAdultPin(event.target.value.replace(/\D/g, '')); setAdultPinError(false); }} /></label>
        {state.parentalPin === undefined && <small id="demo-parental-pin">Demo PIN: {demoParentalPin}</small>}
        {adultPinError && <p role="alert">Incorrect parental PIN.</p>}
      </>}
      <footer><Button onClick={close}>Cancel</Button><Button primary type="submit">Save</Button></footer>
    </form>
  </Dialog>;
}

function RemoteControlPreview() {
  const [enabled, setEnabled] = useState(false);
  const [name, setName] = useState('Living Room');
  const [boot, setBoot] = useState(false);
  const [permission, setPermission] = useState(false);
  return <div className="list-page remote-settings"><ManagementHeading title="Remote control" subtitle="Allow authorized assistants to play media on this TV." />
    <div className="account-box remote-summary"><div className="remote-summary-copy"><h3>{enabled ? 'Remote control is on' : 'Remote control is off'}</h3><p className={`remote-connection ${enabled ? 'connected' : ''}`} role="status"><span aria-hidden="true" />{enabled ? 'Connected to server' : 'Not connected'}</p><small className="muted">When enabled, Android shows a notification while this TV is available.</small></div>
      <Button data-focus-id="remote-toggle" primary={!enabled} aria-disabled={!enabled && !name.trim()} onClick={() => setEnabled(!enabled)}>{enabled ? 'Disable' : 'Enable remote control'}</Button></div>
    <section className="remote-options" aria-label="Remote control settings">
    <div className="setting-row remote-setting-row remote-name-row"><div className="remote-row-copy"><h3 className="remote-row-title">TV name</h3><p className="remote-row-description">This name helps you choose the right TV.</p></div>
      <div className="remote-name-controls"><label className="remote-name-field"><span>DISPLAY NAME</span><input className="remote-name-input" aria-label="TV name" value={name} maxLength={128} onChange={e => setName(e.target.value)} /></label><Button data-focus-id="remote-name" aria-disabled={!enabled || !name.trim()}>Save name</Button></div></div>
    <div className="setting-row remote-setting-row"><div className="remote-row-copy"><h3 className="remote-row-title">Background launch</h3><p className="remote-row-description">{permission ? 'Allowed to open Media Hub for a play request.' : 'Allow this TV to open Media Hub for a play request.'}</p></div><Button data-focus-id="remote-permission" onClick={() => setPermission(!permission)}>Open permission settings</Button></div>
    <div className="setting-row remote-setting-row"><div className="remote-row-copy"><h3 className="remote-row-title">Start after reboot</h3><p className="remote-row-description">Optional. Availability depends on Android and TV firmware.</p></div><Button data-focus-id="remote-boot" aria-pressed={boot} onClick={() => setBoot(!boot)}>{boot ? 'On' : 'Off'}</Button></div>
    <div className="setting-row remote-setting-row"><div className="remote-row-copy"><h3 className="remote-row-title">Device security</h3><p className="remote-row-description">Replace this TV’s private access credential.</p></div><Button data-focus-id="remote-rotate" aria-disabled={!enabled}>Rotate credential</Button></div>
    </section>
    <p className="footnote remote-notice">An administrator must grant each assistant access to this TV and profile. Parental controls remain locked for remote requests.</p>
  </div>;
}
