import { expect, test } from '@playwright/test';
import { ServerApi } from '../src/server-api';

test('scoped mutations retain unrelated titles, including IDs shared by different kinds', async () => {
  const api = new ServerApi({ async request() { return { status: 200, data: {} }; } });
  const id = 'id/with?reserved&characters';
  for (const topic of ['watch', 'favorites']) {
    const movie = await api.watch('movie', id);
    const series = await api.watch('series', id);
    const episodes = await api.series(id);
    const other = await api.series('other');
    const details = await api.details('series', id);
    api.invalidate(topic, { kind: 'series', id });
    expect(await api.watch('movie', id)).toBe(movie);
    expect(await api.watch('series', id)).not.toBe(series);
    expect(await api.series(id)).not.toBe(episodes);
    expect(await api.series('other')).toBe(other);
    expect(await api.details('series', id)).toBe(details);
    api.invalidate(topic);
    expect(await api.watch('movie', id)).not.toBe(movie);
  }
});

test('guide retries update the selected entry and discard results after a portal change', async () => {
  let requests = 0;
  let fail = false;
  const api = new ServerApi({ async request() {
    return { status: fail ? 502 : 200, data: { fetched: ++requests, programs: [] } };
  } });
  const original = await api.epg('one');
  const other = await api.epg('two');
  const [fresh, duplicate] = await Promise.all([api.epg('one', true), api.epg('one', true)]);
  expect(requests).toBe(3);
  expect(fresh).not.toBe(original);
  expect(duplicate).toBe(fresh);
  expect(await api.epg('one')).toBe(fresh);
  expect(await api.epg('two')).toBe(other);
  fail = true;
  await expect(api.epg('one', true)).rejects.toThrow();
  expect(await api.epg('one')).toBe(fresh);
  fail = false;
  const priorPortal = api.archive('one', '2026-12-01', true);
  api.invalidate('portals');
  const current = await api.archive('one', '2026-12-01');
  expect(await priorPortal).not.toBe(current);
  expect(await api.archive('one', '2026-12-01')).toBe(current);
});

test('only matching warm browse pages are reusable', async () => {
  const api = new ServerApi({ async request() { return { status: 200, data: { items: [] } }; } });
  const warm = (category: string, offset = 0) => api.hasBrowsePage('movie', category, 'name', true, offset, 100);
  expect(warm('')).toBe(false);
  await api.catalog('movie');
  expect(warm('')).toBe(true);
  expect(warm('', 100)).toBe(false);
  expect(warm('favorites')).toBe(false);
  expect(api.hasBrowsePage('movie', '', 'name', false, 0, 100)).toBe(false);
  await api.favorites('movie');
  expect(warm('favorites')).toBe(true);
  api.invalidate('favorites', { kind: 'movie', id: '7' });
  expect(warm('favorites')).toBe(false);
  expect(warm('')).toBe(false);
});


test('abandoned browse reads cancel transport and can be retried', async () => {
  let requests = 0;
  let canceled = 0;
  const api = new ServerApi({ async request(_method, _path, _body, _key, signal) {
    if (++requests > 2) return { status: 200, data: { items: [] } };
    return new Promise((_, reject) => {
      signal?.addEventListener('abort', () => {
        canceled++;
        reject(new DOMException('Read cancelled', 'AbortError'));
      }, { once: true });
    });
  } });
  for (const read of [
    (signal: AbortSignal) => api.catalog('movie', 0, '1', '', 100, 'name', true, signal),
    (signal: AbortSignal) => api.favorites('movie', 0, false, 'name', signal),
  ]) {
    const controller = new AbortController();
    const pending = read(controller.signal);
    controller.abort();
    await expect(pending).rejects.toThrow('Read cancelled');
  }
  expect(canceled).toBe(2);
  expect(api.hasBrowsePage('movie', '1', 'name', true, 0, 100)).toBe(false);
  expect(api.hasBrowsePage('movie', 'favorites', 'name', true, 0, 100)).toBe(false);
  await api.catalog('movie', 0, '1');
  expect(requests).toBe(3);
});


test('category invalidation retains unrelated warm indexes and pages', async () => {
  const api = new ServerApi({ async request() { return { status: 200, data: { items: [] } }; } });
  const a = await api.catalogIndex('movie', 'a', 'name', true);
  const b = await api.catalogIndex('movie', 'b', 'name', true);
  const all = await api.catalogIndex('movie', '', 'name', true);
  const tv = await api.catalogIndex('series', 'a', 'name', true);
  await api.catalog('movie', 0, 'a');
  await api.catalog('movie', 0, 'b');
  api.invalidate('catalog', undefined, { kind: 'movie', category: 'a' });
  expect(await api.catalogIndex('movie', 'a', 'name', true)).not.toBe(a);
  expect(await api.catalogIndex('movie', 'b', 'name', true)).toBe(b);
  expect(await api.catalogIndex('movie', '', 'name', true)).not.toBe(all);
  expect(await api.catalogIndex('series', 'a', 'name', true)).toBe(tv);
  expect(api.hasBrowsePage('movie', 'a', 'name', true, 0, 100)).toBe(false);
  expect(api.hasBrowsePage('movie', 'b', 'name', true, 0, 100)).toBe(true);
});
