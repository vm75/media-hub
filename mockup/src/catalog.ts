export type Section = 'Live TV' | 'Movies' | 'TV Series';
export type Kind = Section | 'YouTube';
export interface Media {
  id: string;
  title: string;
  kind: Kind;
  color: string;
  meta: string;
  category: string;
  seconds?: number;
  logo?: string;
  catchup?: boolean;
}

function catalog(kind: Kind, rows: [string, string, string, string, string, number?][]): Media[] {
  return rows.map(([id, title, color, meta, category, seconds]) => ({ id, title, kind, color: '#' + color, meta, category, seconds }));
}

export const movies = catalog('Movies', [
  ['all-pass', 'All Pass', '694639', '2026', 'Drama'],
  ['oppenheimer', 'Oppenheimer', 'a34a12', '2023', 'Drama', 10800],
  ['dune2', 'Dune: Part Two', 'b45616', '2024', 'Sci-Fi', 9960],
  ['inception', 'Inception', '164052', '2010', 'Action', 8880],
  ['interstellar', 'Interstellar', '374958', '2014', 'Adventure', 10140],
  ['batman', 'The Batman', '7b171c', '2022', 'Thriller'],
  ['tenet', 'Tenet', '293c49', '2020', 'Action'],
  ['matrix', 'The Matrix', '235343', '1999', 'Sci-Fi'],
  ['blade', 'Blade Runner 2049', '894629', '2017', 'Sci-Fi'],
  ['dune', 'Dune', '9b4018', '2021', 'Sci-Fi', 9300],
  ['dune-edit', 'Dune: Special Edition', '695441', '2021', 'Adventure'],
]);
export const series = catalog('TV Series', [
  ['breaking', 'Breaking Bad', '8d6c13', '5 Seasons', 'Crime'],
  ['stranger', 'Stranger Things', '6e1725', '4 Seasons', 'Sci-Fi', 3007],
  ['expanse', 'The Expanse', '16465c', '6 Seasons', 'Sci-Fi'],
  ['westworld', 'Westworld', '31353b', '4 Seasons', 'Sci-Fi'],
  ['thrones', 'Game of Thrones', '48585f', '8 Seasons', 'Fantasy'],
  ['mandalorian', 'The Mandalorian', '695441', '3 Seasons', 'Action'],
  ['dragon', 'House of the Dragon', '61432f', '2 Seasons', 'Fantasy'],
  ['succession', 'Succession', '39444a', '4 Seasons', 'Drama'],
  ['prophecy', 'Dune: Prophecy', '584138', '1 Season', 'Drama'],
]);

const liveRows = [
  ['bbc', 'BBC One HD', 'BBC', 'BBC ONE', 'Entertainment'],
  ['bbc2', 'BBC Two HD', 'BBC', 'BBC TWO', 'Entertainment'],
  ['itv', 'ITV HD', 'itv', 'ITV', 'Entertainment'],
  ['c4', 'Channel 4 HD', '4', 'Channel 4', 'Entertainment'],
  ['c5', 'Channel 5 HD', '5', 'Channel 5', 'Entertainment'],
  ['sky', 'Sky Sports Main Event HD', 'sky', 'sky sports', 'Sports'],
  ['cinema', 'Sky Cinema HD', 'sky', 'Sky Cinema', 'Movies'],
  ['discovery', 'Discovery HD', 'D', 'Discovery', 'Documentary'],
  ['natgeo', 'National Geographic HD', '', 'Nat Geo', 'Documentary'],
  ['euro', 'Eurosport HD', 'E', 'Eurosport', 'Sports'],
  ['cnn', 'CNN HD', 'CNN', 'CNN', 'News'],
  ['espn', 'ESPN HD', 'E', 'ESPN', 'Sports'],
  ['hbo', 'HBO HD', 'HBO', 'HBO', 'Movies'],
  ['dune-channel', 'Dune Channel', 'D', 'Dune', 'Movies'],
  ['dune-extra', 'Dune Extra', 'D', 'Dune Extra', 'Movies'],
  ['shop', 'Shopping Live', 'S', 'Shopping', 'Shopping'],
];
export const channels: Media[] = liveRows.map(([id, title, logo, meta, category]) => ({
  id, title, logo, meta, category, kind: 'Live TV', color: '#275339',
  catchup: ['bbc', 'bbc2', 'c4', 'sky', 'cinema'].includes(id),
}));

export const videos = catalog('YouTube', [
  ['hidden', 'The hidden design of everyday objects', '4c5040', 'Today', 'Technology Connections', 1888],
  ['calculus', 'A new way to see calculus', '304c5b', 'Today', '3Blue1Brown', 1174],
  ['slow', 'Exploring the slow-motion world', '584138', 'Yesterday', 'Smarter Every Day', 1601],
  ['light', 'The science of light', '264252', '1 day ago', 'Veritasium', 1458],
  ['display', 'What makes a great display?', '49384d', 'Yesterday', 'Marques Brownlee', 938],
  ['discovery-video', 'An unexpected discovery', '6c4127', '3 days ago', 'Veritasium', 1122],
  ['infinity', 'Understanding infinity', '374660', '5 days ago', 'Veritasium', 1935],
  ['time', 'The physics of time', '63563d', '1 week ago', 'Veritasium', 1269],
  ['experiment', 'A strange experiment', '31443b', '2 weeks ago', 'Veritasium', 1003],
  ['computers', 'How computers work', '564557', '3 weeks ago', 'Veritasium', 1690],
]);

export const media = [...movies, ...series, ...channels, ...videos];
export const getMedia = (id: string) => media.find(item => item.id === id) ?? movies[0];

export const groups: Record<Section, { all: string; total: string; favorites: string; values: [string, string][]; extra: [string, string][] }> = {
  'Live TV': { all: 'All Channels', total: '684', favorites: '12', values: [['News', '42'], ['Sports', '76'], ['Movies', '58'], ['Entertainment', '93'], ['Documentary', '36'], ['Kids', '28'], ['Music', '24'], ['Regional', '48'], ['Others', '67']], extra: [['Adult', '14'], ['Religion', '12'], ['Shopping', '8']] },
  Movies: { all: 'All Movies', total: '12,364', favorites: '128', values: [['Action', '1,246'], ['Adventure', '876'], ['Comedy', '1,032'], ['Drama', '1,078'], ['Sci-Fi', '642'], ['Thriller', '518']], extra: [['Adult', '43'], ['Horror', '411'], ['Musical', '76']] },
  'TV Series': { all: 'All Series', total: '3,486', favorites: '64', values: [['Drama', '1,034'], ['Crime', '412'], ['Sci-Fi', '386'], ['Fantasy', '298'], ['Comedy', '542'], ['Action', '376']], extra: [['Kids', '91'], ['Reality', '133'], ['Soap', '48']] },
};
export const sections: Section[] = ['Live TV', 'Movies', 'TV Series'];
export const excludedDefaults: Record<Section, string[]> = {
  'Live TV': ['Religion', 'Shopping'],
  Movies: ['Adult', 'Horror'],
  'TV Series': ['Reality', 'Soap'],
};
export const subscriptions = ['Veritasium', 'Technology Connections', 'Linus Tech Tips', 'Marques Brownlee', '3Blue1Brown', 'Smarter Every Day', 'Computerphile', 'Tom Scott'];
export const recentChannels = ['bbc', 'sky', 'cnn', 'discovery', 'espn', 'hbo', 'itv', 'bbc2', 'cinema'];
export const recorded = ['Sports News', 'Premier League Highlights', 'Football Today', 'Premier League: Classic Match', 'Matchday Preview', 'Live Football', 'Post-match Analysis', 'The Locker Room'];
export const times = ['08:00 – 09:00', '09:00 – 11:00', '11:00 – 12:00', '12:00 – 14:00', '14:00 – 15:00', '15:00 – 17:00', '17:00 – 18:00', '18:00 – 20:00'];
export const episodes = ['Suzie, Do You Copy?', 'The Mall Rats', 'The Case of the Missing Lifeguard', 'The Sauna Test'];
export function clock(seconds: number) {
  const whole = Math.max(0, Math.floor(seconds));
  const minutes = Math.floor(whole / 60);
  const suffix = String(whole % 60).padStart(2, '0');
  return minutes < 60 ? `${minutes}:${suffix}` : `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, '0')}:${suffix}`;
}

export const titleDetails: Record<string, { synopsis: string; director?: string; cast?: string; year?: string }> = {
  'all-pass': {
    synopsis: 'Three families from different parts of North Chennai come together through circumstances and, despite financial struggles, decide to live under one roof in Sathya Nagar. Their friendship grows into a close-knit bond, with the three families living like one. But when a conflict threatens this unity and puts their relationships at risk, they must face its consequences and decide whether their bond can survive.',
    director: 'Mydeen Pakkir Mydeen',
    cast: 'Dushyanth Jayaprakash, Janany Kunaseelan, Jayaprakash, Senthikumari, Subramaniam Siva, Vinodhini Vaidyanathan, Prasanna Balachandran, Sharath Lohitashwa',
  },
  oppenheimer: {
    synopsis: 'The story of J. Robert Oppenheimer and the development of the atomic bomb during World War II.',
    director: 'Christopher Nolan',
    cast: 'Cillian Murphy, Emily Blunt, Matt Damon',
  },
  breaking: {
    synopsis: "When Walter White, a New Mexico chemistry teacher, is diagnosed with Stage III cancer and given a prognosis of only two years left to live. He becomes filled with a sense of fearlessness and an unrelenting desire to secure his family's financial future at any cost as he enters the dangerous world of drugs and crime.",
    year: '2013',
    cast: 'Bryan Cranston, Aaron Paul, Anna Gunn, Dean Norris, Jonathan Banks, Bob Odenkirk, Betsy Brandt, RJ Mitte',
  },
  stranger: {
    synopsis: 'When a young boy vanishes, a small town uncovers a mystery involving secret experiments, supernatural forces and a strange girl.',
    year: '2016',
    cast: 'Millie Bobby Brown, Finn Wolfhard, Winona Ryder, David Harbour',
  },
};

export function adjacentEpisode(item: Media, episode: string, direction: number) {
  const match = /S(\d+)\s*E(\d+)/i.exec(episode);
  if (!match) return;
  const count = Number.parseInt(item.meta) || 1;
  const length = (season: number) => item.id === 'stranger' && season === 3 ? episodes.length : season % 2 ? 8 : 9;
  let season = Number(match[1]), next = Number(match[2]) + direction;
  if (next < 1) { if (season <= 1) return; next = length(--season); }
  else if (next > length(season)) { if (season >= count) return; season++; next = 1; }
  const label = item.id === 'stranger' && season === 3 ? episodes[next - 1] : 'Episode ' + next;
  return `S${season} E${next} · ${label}`;
}
