// Enable in a test session and reload. Never log titles, keys, profile IDs or URLs.
export const traceUi = typeof window !== 'undefined' && window.sessionStorage.getItem('media-hub-trace') === '1';
