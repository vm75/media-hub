import { useEffect, useState } from 'react';
import { excludedDefaults, getMedia, videos, type Section } from './catalog';

export interface Profile {
  name: string;
  favorites: string[];
  watchNext?: string[];
  dismissedContinue?: string[];
  progress: Record<string, number>;
  history: string[];
  recentChannels?: string[];
  excluded: Record<Section, string[]>;
  channelFavorites: string[];
  playlistFavorites?: string[];
  playlistLinks?: string[];
  youtubeHiddenChannels?: string[];
  youtubeStarts?: Record<string, string>;
  adultUnlocked?: boolean;
}
export type DownloadStatus = 'Downloading' | 'Completed' | 'Queued' | 'Failed' | 'Paused';
export interface Download {
  id: string; mediaId: string; detail: string; status: DownloadStatus; percent: number; size: string;
}
export interface Portal {
  name: string;
  url: string;
  mac?: string;
  mag520?: boolean;
  serial?: string;
  deviceId?: string;
  deviceId2?: string;
  signature?: string;
  prehash?: string;
  hardwareVersion2?: string;
  adid?: string;
  timezone?: string;
  portalUserAgent?: string;
  hardwareVersion?: string;
  imageVersion?: string;
  portalVersion?: string;
  mediaUserAgent?: string;
}
export type LibraryMediaType = 'Movies' | 'TV Shows';
interface LibraryFolder { path: string; scanned: string | null; mediaType?: LibraryMediaType }
export interface State {
  active: number;
  homeColor?: string;
  profiles: Profile[];
  downloads: Download[];
  parentalPin?: string;
  portals: Portal[];
  libraryFolders: LibraryFolder[];
  portal: number;
  google: boolean;
  paired: boolean;
  code: string;
  includeContinue: boolean;
  includeNext: boolean;
  settings: Record<string, string>;
}
export const emptyProfile = (name: string): Profile => ({
  name, favorites: [], progress: {}, history: [], excluded: excludedDefaults, channelFavorites: [], adultUnlocked: false,
});
const seed: State = {
  active: 0,
  profiles: [{
    ...emptyProfile('Personal'),
    favorites: ['bbc', 'sky', 'dune2', 'inception', 'breaking', 'expanse'],
    progress: { 'discovery-video': 1, thrones: 1, expanse: .71, oppenheimer: 1, stranger: .48, dune: .53, tenet: 1, breaking: .66, light: .42, hidden: .57 },
    history: ['discovery-video', 'expanse', 'oppenheimer', 'stranger', 'dune', 'tenet'],
  }, emptyProfile('Family'), emptyProfile('Guest')],
  downloads: [
    { id: 'dune2', mediaId: 'dune2', detail: 'Movie · 2024', status: 'Downloading', percent: 52, size: '4.2 / 8.0 GB' },
    { id: 'stranger-s3', mediaId: 'stranger', detail: 'Season 3 · 2 of 8 episodes', status: 'Downloading', percent: 27, size: '3.8 / 14.2 GB' },
    { id: 'expanse', mediaId: 'expanse', detail: 'Series · 62 episodes', status: 'Queued', percent: 0, size: 'Waiting' },
    { id: 'breaking', mediaId: 'breaking', detail: 'S4 E6 · Episode', status: 'Completed', percent: 100, size: '1.2 GB · on server' },
    { id: 'oppenheimer', mediaId: 'oppenheimer', detail: 'Movie · 2023', status: 'Failed', percent: 0, size: 'Connection lost' },
    { id: 'interstellar', mediaId: 'interstellar', detail: 'Movie · 2014', status: 'Paused', percent: 37, size: '2.1 / 5.7 GB' },
  ],
  portals: [
    { name: 'Main Portal', mac: '02:00:00:00:00:01', url: 'http://portal.example.com/stalker_portal' },
    { name: 'Backup Portal', mac: '02:00:00:00:00:02', url: 'http://backup.example.com/stalker_portal' },
    { name: 'Test Portal', mac: '02:00:00:00:00:03', url: 'http://portal2.example.com/stalker_portal' },
  ],
  libraryFolders: [{ path: '/media/movies', scanned: null, mediaType: 'Movies' }, { path: '/media/tv', scanned: null, mediaType: 'TV Shows' }],
  portal: 0, homeColor: '#3b82f6', google: true, paired: false, code: '123 456 789 012',
  includeContinue: true, includeNext: true, settings: {},
};
export const storageKey = 'media-hub-mockup-v1';
export function useStore() {
  const [state, setState] = useState<State>(() => {
    try {
      const saved = localStorage.getItem(storageKey);
      if (!saved) return seed;
      const restored: State = { ...seed, ...JSON.parse(saved) };
      return { ...restored, profiles: restored.profiles.map(profile => ({
        ...profile,
        recentChannels: profile.recentChannels?.filter(id => getMedia(id).kind === 'Live TV' && getMedia(id).category !== 'Adult'),
        favorites: profile.favorites.filter(id => !videos.some(video => video.id === id)),
        excluded: profile.adultUnlocked === undefined ? { ...profile.excluded, 'Live TV': profile.excluded['Live TV'].filter(name => name !== 'Adult') } : profile.excluded,
        adultUnlocked: false,
      })) };
    } catch {
      return seed;
    }
  });
  useEffect(() => { localStorage.setItem(storageKey, JSON.stringify(state)); }, [state]);
  return [state, setState] as const;
}

export function toggle<T>(list: T[], value: T) {
  return list.includes(value) ? list.filter(entry => entry !== value) : [...list, value];
}
