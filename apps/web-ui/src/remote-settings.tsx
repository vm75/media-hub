import { useEffect, useRef, useState } from 'react';
import type { ServerApi } from './server-api';
import type { RemoteBridge, RemoteStatus } from './remote-control';
import { Button } from './ui';

export function RemoteSettings({ api, remote, grant, profile }: { api: ServerApi; remote: RemoteBridge; grant: string; profile: number }) {
  const [status, setStatus] = useState<RemoteStatus>({ enabled: false });
  const [available, setAvailable] = useState<boolean>();
  const [name, setName] = useState('Living Room');
  const [boot, setBoot] = useState(false);
  const [busy, setBusy] = useState(false);
  const operation = useRef(false);
  const [error, setError] = useState('');
  useEffect(() => {
    let alive = true;
    const update = (s: RemoteStatus) => { if (alive) { setStatus(s); if (s.enabled) setBoot(!!s.boot); } };
    const stop = remote.subscribe(event => { if (event.remoteStatus) update(event.remoteStatus); });
    void remote.status().then(s => { update(s); if (alive && s.name) setName(s.name); }).catch(() => {});
    void api.capabilities().then(c => { if (alive) setAvailable(c.remote_control === true); }).catch(() => { if (alive) setAvailable(false); });
    return () => { alive = false; stop(); };
  }, [api, remote]);
  const run = async (fn: () => Promise<RemoteStatus>) => {
    if (operation.current) return;
    operation.current = true; setBusy(true); setError('');
    try { const s = await fn(); setStatus(s); if (s.enabled) setBoot(!!s.boot); if (s.name) setName(s.name); }
    catch (e) {
      setError(e instanceof Error ? e.message : 'Remote operation failed');
      // Failure can still mean local credentials were erased (e.g. uncertain rotation).
      try { setStatus(await remote.status()); } catch { /* retain last known status */ }
    }
    finally { operation.current = false; setBusy(false); }
  };
  const blocked = busy || !!status.revoking;
  const pending = status.pendingRevocations ?? (status.pendingRevocation ? [status.pendingRevocation] : []);
  return <div className="list-page remote-settings" aria-busy={busy}>
    <header className="management-heading"><div><h2>Remote control</h2><p className="muted">Allow authorized assistants to play media on this TV.</p></div></header>
    <div className="account-box remote-summary">
      <div><h3>{status.enabled ? 'Remote control enabled' : 'Remote control disabled'}</h3>
        <p className={status.connected ? 'good' : 'muted'} role="status">{status.revoking ? 'Revoking device credential…' : status.connected ? '● Connected' : 'Not connected'}</p>
        <small className="muted">A foreground notification remains active while enabled.</small></div>
      <Button data-focus-id="remote-toggle" primary={!status.enabled} aria-disabled={blocked || (!status.enabled && (available !== true || !name.trim()))}
        onClick={() => void run(() => status.enabled ? remote.disable() : remote.enable(grant, profile, name.trim(), boot))}>{status.enabled ? 'Disable' : 'Enable remote control'}</Button>
    </div>
    {available === false && <p className="footnote">Enable remote control on the server first. A trusted HTTPS connection is required.</p>}
    <div className="setting-row remote-setting-row"><label>TV name<input maxLength={128} value={name} readOnly={blocked} onChange={e => setName(e.target.value)} /></label>
      <Button data-focus-id="remote-name" aria-disabled={blocked || !status.enabled || !name.trim()} onClick={() => void run(() => remote.rename(name.trim()))}>Save name</Button></div>
    <div className="setting-row remote-setting-row"><div><h3>Background launch</h3><p className="muted">{status.backgroundLaunch ? 'Permission available' : 'Permission required to launch from another app'}</p></div>
      <Button data-focus-id="remote-permission" aria-disabled={blocked} onClick={() => void run(async () => { await remote.permission(); return remote.status(); })}>Open permission settings</Button></div>
    <div className="setting-row remote-setting-row"><div><h3>Start after reboot</h3><p className="muted">Optional; depends on Android and TV firmware.</p></div>
      <Button data-focus-id="remote-boot" aria-disabled={blocked} aria-pressed={boot} onClick={() => { const next = !boot; if (status.enabled) void run(() => remote.boot(next)); else setBoot(next); }}>{boot ? 'On' : 'Off'}</Button></div>
    <div className="setting-row remote-setting-row"><div><h3>Device credential</h3><p className="muted">Rotate this TV's private credential without displaying it.</p></div>
      <Button data-focus-id="remote-rotate" aria-disabled={blocked || !status.enabled} onClick={() => void run(() => remote.rotate())}>Rotate credential</Button></div>
    {status.enabled && status.deviceId && <p className="footnote remote-device-id">Device ID: {status.deviceId}</p>}
    {(error || status.error) && <p role="alert">{error || status.error}</p>}
    {pending.length > 0 && <div className="footnote remote-device-id" role="alert"><strong>Server revocation not confirmed.</strong> Ask the administrator to revoke or confirm revocation of these device IDs:
      {pending.map(id => <p key={id}>{id}</p>)}</div>}
    <p className="footnote">An administrator must grant each agent access to this device and profile. Parental controls remain locked for remote requests.</p>
  </div>;
}
