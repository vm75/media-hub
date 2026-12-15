import { useEffect, useState } from 'react';
import type { ServerApi } from './server-api';
import type { RemoteBridge, RemoteStatus } from './remote-control';
import { Button } from './ui';

export function RemoteSettings({ api, remote, grant, profile }: { api: ServerApi; remote: RemoteBridge; grant: string; profile: number }) {
  const [status, setStatus] = useState<RemoteStatus>({ enabled: false });
  const [available, setAvailable] = useState<boolean>();
  const [name, setName] = useState('Living Room');
  const [boot, setBoot] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  useEffect(() => {
    let alive = true;
    const update = (s: RemoteStatus) => { if (alive) setStatus(s); };
    const stop = remote.subscribe(event => { if (event.remoteStatus) update(event.remoteStatus); });
    void remote.status().then(s => { update(s); if (alive) { if (s.name) setName(s.name); setBoot(!!s.boot); } }).catch(() => {});
    void api.capabilities().then(c => { if (alive) setAvailable(c.remote_control === true); }).catch(() => { if (alive) setAvailable(false); });
    return () => { alive = false; stop(); };
  }, [api, remote]);
  const run = async (fn: () => Promise<RemoteStatus>) => {
    setBusy(true); setError('');
    try { const s = await fn(); setStatus(s); setBoot(!!s.boot); if (s.name) setName(s.name); }
    catch (e) { setError(e instanceof Error ? e.message : 'Remote operation failed'); }
    finally { setBusy(false); }
  };
  return <div className="list-page">
    <header className="management-heading"><div><h2>Remote control</h2><p className="muted">Allow authorized agents to play media on this TV. Disabled by default.</p></div></header>
    <div className="panel portal"><div><h3>{status.enabled ? 'Enabled' : 'Disabled'}</h3><p className={status.connected ? 'good' : 'muted'}>{status.connected ? '● Connected' : 'Not connected'}</p>
      {status.deviceId && <small>Device ID: {status.deviceId}</small>}
      {available === false && <p className="muted">Enable remote control on the server first. A trusted HTTPS connection is required.</p>}
      <p className="muted">A foreground notification remains active while enabled.</p></div>
      <Button primary={!status.enabled} disabled={busy || (!status.enabled && (available !== true || !name.trim()))}
        onClick={() => void run(() => status.enabled ? remote.disable() : remote.enable(grant, profile, name.trim(), boot))}>{status.enabled ? 'Disable' : 'Enable remote control'}</Button>
    </div>
    <div className="panel portal"><label>TV name<input maxLength={128} value={name} disabled={busy} onChange={e => setName(e.target.value)} /></label>
      <Button disabled={busy || !status.enabled || !name.trim()} onClick={() => void run(() => remote.rename(name.trim()))}>Save name</Button></div>
    <div className="panel portal"><div><h3>Background launch</h3><p className="muted">{status.backgroundLaunch ? 'Permission available' : 'Permission required to launch from another app'}</p></div>
      <Button disabled={busy} onClick={() => void remote.permission().catch(e => setError(String(e.message ?? e)))}>Open permission settings</Button></div>
    <div className="panel portal"><div><h3>Start after reboot</h3><p className="muted">Optional; Android and TV firmware may restrict automatic startup.</p></div>
      <Button disabled={busy} aria-pressed={boot} onClick={() => { const next = !boot; if (status.enabled) void run(() => remote.boot(next)); else setBoot(next); }}>{boot ? 'On' : 'Off'}</Button></div>
    {status.enabled && <div className="panel portal"><div><h3>Device credential</h3><p className="muted">Rotate this TV's private credential without displaying it.</p></div><Button disabled={busy} onClick={() => void run(() => remote.rotate())}>Rotate credential</Button></div>}
    <p className="muted">An administrator must grant each agent access to this device and profile. Parental controls remain locked for remote requests.</p>
    {(error || status.error) && <p role="alert">{error || status.error}</p>}
    {status.pendingRevocation && <p role="alert">Disabled locally. Revoke this device on the server to invalidate its old credential.</p>}
  </div>;
}
