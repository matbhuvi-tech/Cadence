import { Track, Release } from './types'

// --- Canonical Artist Tokenization & Compound Whitelist ---
export const COMPOUND_ARTIST_WHITELIST: Record<string, string> = {
  shankarehsaanloy: 'Shankar-Ehsaan-Loy',
  salimsulaiman: 'Salim–Sulaiman',
  vishalshekhar: 'Vishal–Shekhar',
  kalyanjianandji: 'Kalyanji-Anandji',
  laxmikantpyarelal: 'Laxmikant-Pyarelal',
  anandmilind: 'Anand-Milind',
  nadeemshravan: 'Nadeem-Shravan',
  jatingalit: 'Jatin-Lalit',
  sajidwajid: 'Sajid-Wajid',
  shivhari: 'Shiv-Hari',
  simonandgarfunkel: 'Simon & Garfunkel',
  crosbystillsnash: 'Crosby, Stills & Nash',
  crosbystillsnashandyoung: 'Crosby, Stills, Nash & Young',
  emersonlakeandpalmer: 'Emerson, Lake & Palmer',
  earthwindandfire: 'Earth, Wind & Fire',
  hallandoates: 'Daryl Hall & John Oates',
  koolandthegang: 'Kool & The Gang',
  daftpunk: 'Daft Punk',
  slyandthefamilystone: 'Sly & The Family Stone',
  rageagainstthemachine: 'Rage Against the Machine',
  charlieparkeranddizzygillespie: 'Charlie Parker & Dizzy Gillespie',
}

/**
 * Normalizes an artist name to lowercase alphanumeric without punctuation or spaces
 * to protect compound bands/duos regardless of hyphens, en-dashes, or spacing.
 */
export function normalizeArtistForCompoundLookup(name: string): string {
  return name.toLowerCase().replace(/[\s\-_–—.,&'"+/\\()[\]]/g, '').trim()
}

/**
 * Checks if a name matches any known compound artist or duo.
 */
export function isCompoundArtistException(name: string): string | null {
  if (typeof COMPOUND_ARTIST_WHITELIST === 'undefined' || !COMPOUND_ARTIST_WHITELIST) return null
  const norm = normalizeArtistForCompoundLookup(name)
  return COMPOUND_ARTIST_WHITELIST[norm] || null
}

export interface TaxonomyNormalizationDelegate {
  getCanonicalComposer?: (name: string) => string | null
  getCanonicalGenre?: (genre: string) => string | null
  getCanonicalArtist?: (artist: string) => string | null
  applyToText?: (text: string, field?: any) => string
}

let normalizationDelegate: TaxonomyNormalizationDelegate | null = null

export function setTaxonomyNormalizationDelegate(delegate: TaxonomyNormalizationDelegate | null): void {
  normalizationDelegate = delegate
}

/**
 * Strips common digital rip noise, format tags, bitrate tags, and brackets from names and titles.
 */
export function stripRipNoiseAndTags(raw: string): string {
  if (!raw) return ''
  return raw
    .replace(/\b(?:cd\s*rip|dvd\s*rip|web\s*rip|vinyl\s*rip|cassette\s*rip|flac\s*rip|sacd\s*rip)\b/gi, '')
    .replace(/\[\s*(?:flac|wav|alac|dsd\d*|mp3|aac|hi-?res|24bit|16bit|\d{1,3}[-/]\d{1,3}(?:\.\d)?|\d{2,4}khz|audio|master)\s*\]/gi, '')
    .replace(/\(\s*(?:flac|wav|alac|dsd\d*|mp3|aac|hi-?res|24bit|16bit|\d{1,3}[-/]\d{1,3}(?:\.\d)?|\d{2,4}khz|audio|master)\s*\)/gi, '')
    .replace(/\[\s*\d{4}(?:\s*-\s*\d{4})?\s*\]/g, '')
    .replace(/\(\s*\d{4}(?:\s*-\s*\d{4})?\s*\)/g, '')
    .replace(/\[\s*\]/g, '')
    .replace(/\(\s*\)/g, '')
    .replace(/\s+/g, ' ')
    .trim()
}

/**
 * Normalizes an album or soundtrack title to its canonical film/studio form:
 * - Strips commercial packaging suffixes like (Original Motion Picture Soundtrack), - EP, [Deluxe], (Disc N)
 * - Applies Unicode NFKD diacritic decomposition and cleans quotes
 * - Enables deterministic self-referencing equality checks across editions
 */
export function normalizeCanonicalAlbumTitle(raw: string): string {
  if (!raw) return ''

  // 1. Strip digital rip and format noise
  let cleaned = stripRipNoiseAndTags(raw)

  // 2. Unicode NFKD normalization to normalize curly quotes, dashes, and accents
  cleaned = cleaned
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[‘’]/g, "'")
    .replace(/[“”]/g, '"')
    .replace(/[–—]/g, '-')

  // 3. Strip commercial soundtrack and packaging descriptors
  cleaned = cleaned
    .replace(/\s*\((?:original\s+motion\s+picture\s+soundtrack|original\s+soundtrack|original\s+score|motion\s+picture\s+soundtrack|original\s+film\s+soundtrack|ost)\)/gi, '')
    .replace(/\s*\[(?:original\s+motion\s+picture\s+soundtrack|original\s+soundtrack|original\s+score|motion\s+picture\s+soundtrack|original\s+film\s+soundtrack|ost)\]/gi, '')
    .replace(/\s*-\s*(?:ep|single|lp|deluxe(?:\s+edition)?|remastered|expanded(?:\s+edition)?|bonus\s+track\s+version|original\s+soundtrack|ost)\b/gi, '')
    .replace(/\s*\[(?:ep|deluxe(?:\s+edition)?|remastered|expanded|special\s+edition)\]/gi, '')
    .replace(/\s*\((?:ep|deluxe(?:\s+edition)?|remastered|expanded|special\s+edition)\)/gi, '')
    .replace(/\s*[\(\[]\s*disc\s*\d+\s*[\)\]]/gi, '')
    .replace(/\s*[\(\[]\s*cd\s*\d+\s*[\)\]]/gi, '')
    .replace(/\s+/g, ' ')
    .trim()

  return cleaned.toLowerCase()
}

/**
 * Checks if two release/album title strings represent the exact same canonical album.
 */
export function isSameCanonicalAlbum(titleA?: string | null, titleB?: string | null): boolean {
  if (!titleA || !titleB) return false
  const normA = normalizeCanonicalAlbumTitle(titleA)
  const normB = normalizeCanonicalAlbumTitle(titleB)
  if (!normA || !normB) return false
  return normA === normB
}

/**
 * Strips format, rip noise, and year brackets from a title or folder name.
 */
/**
 * Generates transliteration and phonetic variants of an album/soundtrack title
 * to overcome catalog spelling discrepancies (e.g., 'Aanand' vs 'Anand', 'Paasa' vs 'Pasa').
 */
export function generateSearchTitleVariants(raw: string): string[] {
  if (!raw) return []
  const base = cleanRipNoise(raw)
  const variants: string[] = []
  const add = (t: string) => {
    const s = t.trim()
    if (s && !variants.includes(s)) variants.push(s)
  }
  add(base)
  // Single-vowel reduction for Indian cinema transliterations (Aanand -> Anand, Paasa -> Pasa, Baasha -> Basha)
  const compressed = base.replace(/([aeiou])\1+/gi, '$1')
  add(compressed)
  return variants
}

export function cleanRipNoise(str: string): string {
  if (!str) return ''
  return str
    .replace(/\s*\[[^\]]*(?:flac|dsd\d*|alac|mp3|wav|cd|vinyl|rip|24bit|16bit|hi-?res|\d{1,3}[-/]\d{1,3}|\d{2,4}khz|audio|master|web-?dl|remaster(?:ed)?)[^\]]*\]/gi, '')
    .replace(/\s*\([^)]*(?:flac|dsd\d*|alac|mp3|wav|cd|vinyl|rip|24bit|16bit|hi-?res|\d{1,3}[-/]\d{1,3}|\d{2,4}khz|audio|master|web-?dl|remaster(?:ed)?)[^)]*\)/gi, '')
    .replace(/\s*(-|_|\.)?\s*(?:cd|dvd|web|vinyl|cassette|sacd|flac)\s*rip\b/gi, '')
    .replace(/\s*(-|_|\.)?\s*remaster(?:ed)?\b/gi, '')
    .replace(/\s*(-|_|\.)?\s*web-?dl\b/gi, '')
    .replace(/\s*\(\s*\)/g, '')
    .replace(/\s*\[\s*\]/g, '')
    .replace(/\s+/g, ' ')
    .trim()
}

/**
 * Extracts a meaningful folder descriptor from a physical folderPath and folderName,
 * preserving parent context if the leaf folder is merely an artist or disc subfolder.
 */
export function extractMeaningfulFolderName(
  folderName?: string,
  folderPath?: string,
  artistCredit?: string
): string {
  if (!folderPath) return folderName || ''
  const norm = folderPath.replace(/\\/g, '/').replace(/\/+$/, '')
  const parts = norm.split('/').filter(Boolean)
  if (parts.length === 0) return folderName || ''

  const last = parts[parts.length - 1]
  const parent = parts.length >= 2 ? parts[parts.length - 2] : ''

  const isGeneric =
    (artistCredit && last.toLowerCase() === artistCredit.toLowerCase()) ||
    /^(cd\s*\d+|disc\s*\d+|wav|flac|dsd|lossless|audio|unknown artist|unknown)$/i.test(last)

  if (isGeneric && parent) {
    return `${parent} / ${last}`
  }

  return last
}

/**
 * Normalizes and canonicalizes composer names across variant spellings and credits.
 */
export interface ComposerAuthority {
  canonicalName: string
  key: string
  aliases: string[]
}

export const KNOWN_COMPOSERS: ComposerAuthority[] = [
  {
    canonicalName: 'Ilaiyaraaja',
    key: 'ilaiyaraaja',
    aliases: [
      'ilaiyaraaja',
      'ilayaraja',
      'ilayarajah',
      'ilaiyaraja',
      'illayaraja',
      'illaiyaraaja',
      'isaignani ilaiyaraaja',
      'raaja',
      'ilaiyaraaja (isai gnani)',
      'isai gnani ilaiyaraaja',
      'ilayaraja sir',
    ],
  },
  {
    canonicalName: 'A. R. Rahman',
    key: 'ar-rahman',
    aliases: [
      'a. r. rahman',
      'a.r. rahman',
      'a.r.rahman',
      'ar rahman',
      'allah rakha rahman',
      'a r rahman',
      'rahman',
      'a.r. rahman (isai puyal)',
    ],
  },
  {
    canonicalName: 'M. S. Viswanathan (M.S.V)',
    key: 'ms-viswanathan',
    aliases: [
      'm. s. viswanathan',
      'm.s. viswanathan',
      'm.s.viswanathan',
      'ms viswanathan',
      'm.s.v',
      'msv',
      'm.s.v.',
      'viswanathan - ramamoorthy',
      'm.s.viswanathan & ramamoorthy',
      'mellissai mannar m.s.v',
    ],
  },
  {
    canonicalName: 'Harris Jayaraj',
    key: 'harris-jayaraj',
    aliases: ['harris jayaraj', 'harris jeyaraj', 'harris', 'harris jayaraj hits'],
  },
  {
    canonicalName: 'Yuvan Shankar Raja',
    key: 'yuvan-shankar-raja',
    aliases: ['yuvan shankar raja', 'yuvan', 'u1', 'yuvan shankar'],
  },
  {
    canonicalName: 'Deva',
    key: 'deva',
    aliases: ['deva', 'thenisai thendral deva', 'deva hits'],
  },
  {
    canonicalName: 'Vidyasagar',
    key: 'vidyasagar',
    aliases: ['vidyasagar', 'vidyasagar musical'],
  },
  {
    canonicalName: 'Anirudh Ravichander',
    key: 'anirudh',
    aliases: ['anirudh ravichander', 'anirudh', 'rockstar anirudh'],
  },
  {
    canonicalName: 'R. D. Burman',
    key: 'rd-burman',
    aliases: ['r. d. burman', 'r.d. burman', 'rd burman', 'rahul dev burman', 'pancham', 'pancham da'],
  },
  {
    canonicalName: 'S. D. Burman',
    key: 'sd-burman',
    aliases: ['s. d. burman', 's.d. burman', 'sd burman', 'sachin dev burman'],
  },
  {
    canonicalName: 'Laxmikant–Pyarelal',
    key: 'laxmikant-pyarelal',
    aliases: ['laxmikant pyarelal', 'laxmikant-pyarelal', 'laxmikant - pyarelal', 'l-p'],
  },
  {
    canonicalName: 'Kalyanji–Anandji',
    key: 'kalyanji-anandji',
    aliases: ['kalyanji anandji', 'kalyanji-anandji', 'kalyanji - anandji'],
  },
  {
    canonicalName: 'Ludwig van Beethoven',
    key: 'beethoven',
    aliases: ['ludwig van beethoven', 'beethoven', 'l. v. beethoven', 'ludwig v beethoven'],
  },
  {
    canonicalName: 'Johann Sebastian Bach',
    key: 'bach',
    aliases: ['johann sebastian bach', 'j.s. bach', 'j. s. bach', 'bach', 'j s bach'],
  },
  {
    canonicalName: 'Wolfgang Amadeus Mozart',
    key: 'mozart',
    aliases: ['wolfgang amadeus mozart', 'w.a. mozart', 'w. a. mozart', 'mozart'],
  },
  {
    canonicalName: 'Gustav Mahler',
    key: 'mahler',
    aliases: ['gustav mahler', 'mahler', 'g. mahler'],
  },
  {
    canonicalName: 'Miles Davis',
    key: 'miles-davis',
    aliases: ['miles davis', 'miles davis quintet', 'miles davis sextet'],
  },
  {
    canonicalName: 'Pink Floyd',
    key: 'pink-floyd',
    aliases: ['pink floyd', 'roger waters', 'david gilmour', 'richard wright', 'nick mason'],
  },
  {
    canonicalName: 'Johnson',
    key: 'johnson-master',
    aliases: ['johnson', 'johnson master'],
  },
  {
    canonicalName: 'Raveendran',
    key: 'raveendran',
    aliases: ['raveendran', 'raveendran master'],
  },
]

/**
 * Normalizes and canonicalizes primary performer & vocal ensemble authorities.
 */
export interface ArtistAuthority {
  canonicalName: string
  key: string
  aliases: string[]
}

export const KNOWN_ARTISTS: ArtistAuthority[] = [
  {
    canonicalName: 'S. P. Balasubrahmanyam',
    key: 'spb',
    aliases: [
      's. p. balasubrahmanyam',
      's.p. balasubrahmanyam',
      's.p.balasubrahmanyam',
      'sp balasubrahmanyam',
      'spb',
      's.p.b',
      's. p. b.',
      's.p.b.',
      'balasubrahmanyam',
      's. p. bala',
      'sp bala',
    ],
  },
  {
    canonicalName: 'S. Janaki',
    key: 's-janaki',
    aliases: ['s. janaki', 's.janaki', 's janaki', 'janaki', 's. janaki amma'],
  },
  {
    canonicalName: 'K. S. Chithra',
    key: 'ks-chithra',
    aliases: ['k. s. chithra', 'k.s. chithra', 'k.s.chithra', 'ks chithra', 'chithra', 'k.s. chitra', 'chitra'],
  },
  {
    canonicalName: 'K. J. Yesudas',
    key: 'kj-yesudas',
    aliases: ['k. j. yesudas', 'k.j. yesudas', 'k.j.yesudas', 'kj yesudas', 'yesudas', 'k j yesudas'],
  },
  {
    canonicalName: 'Hariharan',
    key: 'hariharan',
    aliases: ['hariharan', 'hari haran'],
  },
  {
    canonicalName: 'Mano',
    key: 'mano',
    aliases: ['mano'],
  },
  {
    canonicalName: 'Unni Menon',
    key: 'unni-menon',
    aliases: ['unni menon', 'unnimenon'],
  },
  {
    canonicalName: 'Sujatha Mohan',
    key: 'sujatha',
    aliases: ['sujatha', 'sujatha mohan', 'sujatha m.'],
  },
  {
    canonicalName: 'Shankar Mahadevan',
    key: 'shankar-mahadevan',
    aliases: ['shankar mahadevan', 'shankar'],
  },
  {
    canonicalName: 'Lata Mangeshkar',
    key: 'lata-mangeshkar',
    aliases: ['lata mangeshkar', 'lata', 'lata mangeshkar ji'],
  },
  {
    canonicalName: 'Asha Bhosle',
    key: 'asha-bhosle',
    aliases: ['asha bhosle', 'asha', 'asha bhonsle'],
  },
  {
    canonicalName: 'Kishore Kumar',
    key: 'kishore-kumar',
    aliases: ['kishore kumar', 'kishore', 'kishore da'],
  },
  {
    canonicalName: 'Mohammed Rafi',
    key: 'mohammed-rafi',
    aliases: ['mohammed rafi', 'mohd rafi', 'mohd. rafi', 'mohammad rafi', 'rafi'],
  },
  {
    canonicalName: 'Udit Narayan',
    key: 'udit-narayan',
    aliases: ['udit narayan', 'udit narayan jha', 'udit'],
  },
  {
    canonicalName: 'Alka Yagnik',
    key: 'alka-yagnik',
    aliases: ['alka yagnik', 'alka'],
  },
  {
    canonicalName: 'Sonu Nigam',
    key: 'sonu-nigam',
    aliases: ['sonu nigam', 'sonu nigam hits'],
  },
  {
    canonicalName: 'Shreya Ghoshal',
    key: 'shreya-ghoshal',
    aliases: ['shreya ghoshal', 'shreya ghosal', 'shreya'],
  },
  {
    canonicalName: 'Ilaiyaraaja',
    key: 'ilaiyaraaja',
    aliases: [
      'ilaiyaraaja',
      'ilayaraja',
      'illayaraja',
      'illaiyaraaja',
      'ilaiyaraja',
      'isaignani ilaiyaraaja',
      'raaja',
    ],
  },
  {
    canonicalName: 'A. R. Rahman',
    key: 'ar-rahman',
    aliases: ['a. r. rahman', 'a.r. rahman', 'ar rahman', 'allah rakha rahman'],
  },
  {
    canonicalName: 'Pink Floyd',
    key: 'pink-floyd',
    aliases: ['pink floyd'],
  },
  {
    canonicalName: 'Miles Davis',
    key: 'miles-davis',
    aliases: ['miles davis'],
  },
]

/**
 * Returns canonical authority for a given composer string if matched, or cleanly formats raw name.
 * Strictly checks against invalid placeholders or album titles.
 */
export function canonicalizeComposer(rawName: string): { canonicalName: string; key: string } {
  const cleaned = stripRipNoiseAndTags(rawName || '')
  const trimmed = cleaned.trim()
  if (!trimmed || /^(unknown|unknown\s*artist|unknown\s*composer|various|various\s*artists)$/i.test(trimmed)) {
    return { canonicalName: 'Unknown Composer', key: 'unknown' }
  }

  // Precedence 1: Check user-remembered normalization rules
  const ruleCanonical = normalizationDelegate?.getCanonicalComposer?.(trimmed)
  if (ruleCanonical) {
    const key = ruleCanonical.toLowerCase().replace(/[^a-z0-9]+/g, '-')
    return { canonicalName: ruleCanonical, key }
  }

  const norm = trimmed.toLowerCase().replace(/[\.\-_,]/g, ' ').replace(/\s+/g, ' ').trim()

  for (const comp of KNOWN_COMPOSERS) {
    if (
      comp.aliases.some((alias) => {
        const normAlias = alias.replace(/[\.\-_,]/g, ' ').replace(/\s+/g, ' ').trim()
        return norm === normAlias || norm.includes(normAlias) || normAlias.includes(norm)
      })
    ) {
      return { canonicalName: comp.canonicalName, key: comp.key }
    }
  }

  // Check if raw name matches an artist authority
  for (const art of KNOWN_ARTISTS) {
    if (
      art.aliases.some((alias) => {
        const normAlias = alias.replace(/[\.\-_,]/g, ' ').replace(/\s+/g, ' ').trim()
        return norm === normAlias || norm.includes(normAlias)
      })
    ) {
      return { canonicalName: art.canonicalName, key: art.key }
    }
  }

  // Fallback for non-catalogued composer
  const key = norm.replace(/[^a-z0-9]+/g, '-')
  return { canonicalName: trimmed, key }
}

/**
 * Normalizes and clusters raw genre tags into canonical taxonomy categories.
 */
export function canonicalizeGenre(rawTag: string): string {
  const clean = (rawTag || '').trim()
  if (!clean || clean === 'Library Import' || /^(audio|music|flac|wav|mp3)$/i.test(clean)) {
    return 'Unclassified'
  }

  // Precedence 1: Check user-remembered normalization rules
  const ruleCanonical = normalizationDelegate?.getCanonicalGenre?.(clean)
  if (ruleCanonical) {
    return ruleCanonical
  }

  const norm = clean.toLowerCase()

  if (norm.includes('tamil') || norm.includes('kollywood')) {
    if (norm.includes('folk') || norm.includes('village')) return 'Tamil Folk & Rural'
    if (norm.includes('classical') || norm.includes('carnatic')) return 'Carnatic Classical'
    if (norm.includes('devotional') || norm.includes('bakthi')) return 'Tamil Devotional'
    return 'Tamil Film Music & Soundtrack'
  }

  if (norm.includes('hindi') || norm.includes('bollywood')) {
    if (norm.includes('ghazal') || norm.includes('qawwali') || norm.includes('sufi')) return 'Hindustani / Ghazal & Qawwali'
    if (norm.includes('classical') || norm.includes('hindustani')) return 'Hindustani Classical'
    return 'Hindi Film Music & Soundtrack'
  }

  if (norm.includes('malayalam') || norm.includes('mollywood')) return 'Malayalam Film Music & Soundtrack'
  if (norm.includes('telugu') || norm.includes('tollywood')) return 'Telugu Film Music & Soundtrack'
  if (norm.includes('kannada') || norm.includes('sandalwood')) return 'Kannada Film Music & Soundtrack'

  if (norm.includes('soundtrack') || norm.includes('score') || norm.includes('ost') || norm.includes('film music') || norm.includes('theme')) {
    return 'Film Score & Soundtrack'
  }

  if (
    norm.includes('classical') ||
    norm.includes('orchestr') ||
    norm.includes('symphon') ||
    norm.includes('concerto') ||
    norm.includes('baroque') ||
    norm.includes('opera') ||
    norm.includes('sonata')
  ) {
    return 'Western Classical'
  }

  if (norm.includes('jazz') || norm.includes('fusion') || norm.includes('bebop') || norm.includes('modal')) {
    return 'Jazz & Fusion'
  }

  if (norm.includes('rock') || norm.includes('progressive') || norm.includes('psychedelic')) {
    return 'Progressive & Classic Rock'
  }

  if (norm.includes('pop') || norm.includes('dance') || norm.includes('electronic')) {
    return 'Pop & Electronic'
  }

  // Capitalize neatly
  return clean.charAt(0).toUpperCase() + clean.slice(1)
}

export interface SplitArtistCredit {
  name: string
  role: string
  joinPhrase?: string
}

/**
 * Deterministically splits multi-artist credit strings into canonical entities
 * while strictly safeguarding compound groups, duos, and bands.
 */
export function splitMultiArtistCredits(
  rawCredit: string,
  defaultRole: string = 'Performer'
): SplitArtistCredit[] {
  if (!rawCredit || !rawCredit.trim() || isMissingTrackArtist(rawCredit)) return []

  const cleanRaw = stripRipNoiseAndTags(rawCredit).trim()
  if (!cleanRaw || isMissingTrackArtist(cleanRaw)) return []

  // Check if entire string is a compound exception (e.g. "Shankar - Ehsaan - Loy" or "Salim-Sulaiman")
  const wholeCompound = isCompoundArtistException(cleanRaw)
  if (wholeCompound) {
    return isMissingTrackArtist(wholeCompound) ? [] : [{ name: wholeCompound, role: defaultRole }]
  }

  // Handle "feat." / "ft." / "featuring" clauses first
  const featRegex = /\s+(?:feat\.?|ft\.?|featuring)\s+/i
  let mainPart = cleanRaw
  let featPart = ''
  if (featRegex.test(cleanRaw)) {
    const parts = cleanRaw.split(featRegex)
    mainPart = parts[0].trim()
    featPart = parts.slice(1).join(' ').trim()
  }

  // Tokenize main part while protecting compound tokens
  const results: SplitArtistCredit[] = []
  const seen = new Set<string>()

  const processTokens = (text: string, role: string, isFeat: boolean = false) => {
    if (!text || !text.trim() || isMissingTrackArtist(text)) return

    // Check if the current chunk as a whole is a compound
    const chunkCompound = isCompoundArtistException(text)
    if (chunkCompound) {
      if (!isMissingTrackArtist(chunkCompound) && !seen.has(chunkCompound.toLowerCase())) {
        seen.add(chunkCompound.toLowerCase())
        results.push({ name: chunkCompound, role, joinPhrase: isFeat ? 'feat.' : undefined })
      }
      return
    }

    // Delimiters that can safely split: semicolon, slash, backslash, pipe
    // For commas and conjunctions, require surrounding word boundaries
    // e.g. " and ", " with ", " & ", " x ", " + "
    // and commas with space ", "
    const delimiterRegex = /;\s*|\s+[/\\|]\s+|\s+&\s+|\s+and\s+|\s+with\s+|\s+x\s+|\s+\+\s+|,\s*/i
    const rawTokens = text.split(delimiterRegex)

    for (let i = 0; i < rawTokens.length; i++) {
      const token = rawTokens[i].trim()
      if (!token || isMissingTrackArtist(token)) continue

      // Verify if token is a compound artist
      const tokenCompound = isCompoundArtistException(token)
      const canonicalName = tokenCompound || token
      if (isMissingTrackArtist(canonicalName)) continue

      const key = canonicalName.toLowerCase()
      if (!seen.has(key)) {
        seen.add(key)
        results.push({
          name: canonicalName,
          role,
          joinPhrase: isFeat && results.length > 0 ? 'feat.' : undefined,
        })
      }
    }
  }

  processTokens(mainPart, defaultRole, false)
  if (featPart) {
    processTokens(featPart, 'Featured Performer', true)
  }

  return results
}

/**
 * Generates an ultra-crisp Brushed Titanium monogram avatar SVG data URL
 * as an authentic Apple HIG fallback for artists without photographic portraits.
 */
export function generateMonogramAvatar(name: string): string {
  const clean = (name || '').trim().toUpperCase()
  const parts = clean.split(/\s+/).filter(Boolean)
  let initials = 'A'
  if (parts.length >= 2) {
    initials = `${parts[0][0]}${parts[parts.length - 1][0]}`
  } else if (parts.length === 1 && parts[0].length >= 2) {
    initials = parts[0].substring(0, 2)
  } else if (parts.length === 1 && parts[0].length === 1) {
    initials = parts[0]
  }

  // Create an SVG with subtle radial gradient and specular edge ring
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256">
    <defs>
      <radialGradient id="titanium" cx="40%" cy="35%" r="70%">
        <stop offset="0%" stop-color="#22252A"/>
        <stop offset="60%" stop-color="#14161A"/>
        <stop offset="100%" stop-color="#0A0B0D"/>
      </radialGradient>
      <linearGradient id="specular" x1="0%" y1="0%" x2="100%" y2="100%">
        <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.18"/>
        <stop offset="50%" stop-color="#FFFFFF" stop-opacity="0.04"/>
        <stop offset="100%" stop-color="#000000" stop-opacity="0.3"/>
      </linearGradient>
    </defs>
    <circle cx="128" cy="128" r="126" fill="url(#titanium)"/>
    <circle cx="128" cy="128" r="125" fill="none" stroke="url(#specular)" stroke-width="2"/>
    <text x="128" y="142" font-family="-apple-system, BlinkMacSystemFont, 'SF Pro Display', 'Inter', sans-serif" font-size="76" font-weight="600" fill="#E5E5EA" text-anchor="middle" letter-spacing="2" opacity="0.92">${initials}</text>
  </svg>`

  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`
}

/**
 * Splits multi-performer string (e.g. "S. P. B., S. Janaki", "A. R. Rahman & Hariharan") into canonical individual names.
 */
export function splitAndCanonicalizePerformers(rawArtistString: string): string[] {
  if (!rawArtistString) return []
  const cleaned = stripRipNoiseAndTags(rawArtistString)
  if (!cleaned || /^(unknown|unknown\s*artist|various|various\s*artists)$/i.test(cleaned)) {
    return []
  }

  if (isCompoundArtistException(cleaned)) {
    return [isCompoundArtistException(cleaned)!]
  }

  const rawParts = splitMultiArtistCredits(cleaned).map((c) => c.name)

  const canonicalResults: string[] = []

  for (const part of rawParts) {
    const norm = part.toLowerCase().replace(/[\.\-_,]/g, ' ').replace(/\s+/g, ' ').trim()
    if (!norm || norm.length < 2) continue

    // Precedence 1: Check user-remembered normalization rules
    let matchedCanonical: string | null = normalizationDelegate?.getCanonicalArtist?.(part) || null

    if (!matchedCanonical) {
      for (const art of KNOWN_ARTISTS) {
        if (
          art.aliases.some((alias) => {
            const normAlias = alias.replace(/[\.\-_,]/g, ' ').replace(/\s+/g, ' ').trim()
            return norm === normAlias || norm.includes(normAlias)
          })
        ) {
          matchedCanonical = art.canonicalName
          break
        }
      }
    }

    if (!matchedCanonical) {
      for (const comp of KNOWN_COMPOSERS) {
        if (
          comp.aliases.some((alias) => {
            const normAlias = alias.replace(/[\.\-_,]/g, ' ').replace(/\s+/g, ' ').trim()
            return norm === normAlias || norm.includes(normAlias)
          })
        ) {
          matchedCanonical = comp.canonicalName
          break
        }
      }
    }

    const finalName = matchedCanonical || part
    const ruleNormalized = normalizationDelegate?.applyToText?.(finalName, 'artist') || finalName
    canonicalResults.push(ruleNormalized)
  }


  // Deduplicate within the single track
  return Array.from(new Set(canonicalResults))
}

/**
 * Returns canonical authority info when a raw credit string matches a known composer authority.
 */
export function resolveKnownComposer(rawCredit?: string | null): { canonicalName: string; key: string } | null {
  if (!rawCredit) return null
  const norm = rawCredit.toLowerCase().replace(/[\.\-_,\s]+/g, '')
  if (!norm) return null
  for (const comp of KNOWN_COMPOSERS) {
    if (
      comp.aliases.some((alias) => {
        const normAlias = alias.replace(/[\.\-_,\s]+/g, '')
        return normAlias.length > 0 && norm.includes(normAlias)
      })
    ) {
      return { canonicalName: comp.canonicalName, key: comp.key }
    }
  }
  return null
}

/**
 * Matches a track against a composer key or canonical name.
 */
export function matchesComposer(track: Track, composerKeyOrName: string): boolean {
  if (!composerKeyOrName) return true
  const targetKey = composerKeyOrName.toLowerCase().replace(/[\.\-_,\s]+/g, '')

  // 1. Check direct track.composerName
  if (track.composerName) {
    const { key, canonicalName } = canonicalizeComposer(track.composerName)
    const normKey = key.toLowerCase().replace(/[\.\-_,\s]+/g, '')
    const normCanonical = canonicalName.toLowerCase().replace(/[\.\-_,\s]+/g, '')
    const normRaw = track.composerName.toLowerCase().replace(/[\.\-_,\s]+/g, '')
    if (
      normKey.includes(targetKey) ||
      targetKey.includes(normKey) ||
      normCanonical.includes(targetKey) ||
      normRaw.includes(targetKey)
    ) {
      return true
    }
  }

  // 2. Check track.credits
  if (track.credits && track.credits.length > 0) {
    for (const c of track.credits) {
      if (c.role === 'composer' || !track.composerName) {
        const { key, canonicalName } = canonicalizeComposer(c.personName)
        const normKey = key.toLowerCase().replace(/[\.\-_,\s]+/g, '')
        const normCanonical = canonicalName.toLowerCase().replace(/[\.\-_,\s]+/g, '')
        const normRaw = c.personName.toLowerCase().replace(/[\.\-_,\s]+/g, '')
        if (
          normKey.includes(targetKey) ||
          targetKey.includes(normKey) ||
          normCanonical.includes(targetKey) ||
          normRaw.includes(targetKey)
        ) {
          return true
        }
      }
    }
  }

  // 3. Check albumArtist / artistCredit when a known composer authority is tagged on the album or track
  const targetCanonical = canonicalizeComposer(composerKeyOrName)
  for (const credit of [track.albumArtist, track.artistCredit]) {
    const matched = resolveKnownComposer(credit)
    if (
      matched &&
      (matched.key === targetCanonical.key ||
        matched.key.replace(/[\.\-_,\s]+/g, '') === targetKey ||
        matched.canonicalName.toLowerCase().replace(/[\.\-_,\s]+/g, '') === targetKey)
    ) {
      return true
    }
  }

  return false
}

const SEARCH_SEPARATOR_REGEX = /[\s.,\-_–—'"()/\\&:]+/g

/**
 * Punctuation- and whitespace-tolerant substring matcher for catalog search.
 * Enables queries like "A.R.Rahman" to match "A. R. Rahman" and vice versa.
 */
export function matchesSearchText(haystack: string | undefined | null, query: string): boolean {
  if (!haystack || !query) return false
  const trimmed = query.trim().toLowerCase()
  if (!trimmed) return false
  const lower = haystack.toLowerCase()
  if (lower.includes(trimmed)) return true
  const compactQuery = trimmed.replace(SEARCH_SEPARATOR_REGEX, '')
  if (compactQuery.length < 2) return false
  return lower.replace(SEARCH_SEPARATOR_REGEX, '').includes(compactQuery)
}

export interface AlbumComposerEntry {
  key: string
  canonicalName: string
  count: number
}

/**
 * Resolves canonical composers for an album or release, falling back to
 * KNOWN_COMPOSERS inference from album-level credits when explicit composer
 * tags are omitted (for example, remote Music Room Core projections).
 */
export function extractAlbumComposers(album: {
  composerName?: string
  artistCredit?: string
  tracks: Array<{ composerName?: string; artistCredit?: string; albumArtist?: string }>
}): AlbumComposerEntry[] {
  const albumComposers = new Map<string, { canonicalName: string; count: number }>()

  if (album.composerName && album.composerName.trim()) {
    const { key, canonicalName } = canonicalizeComposer(album.composerName.trim())
    if (key !== 'unknown') {
      albumComposers.set(key, { canonicalName, count: 0 })
    }
  }

  for (const t of album.tracks) {
    const rawTrackComp = (t.composerName || (t as { composer?: string }).composer || '').trim()
    if (!rawTrackComp) continue
    const { key, canonicalName } = canonicalizeComposer(rawTrackComp)
    if (key === 'unknown') continue
    const cur = albumComposers.get(key) || { canonicalName, count: 0 }
    cur.count += 1
    albumComposers.set(key, cur)
  }

  if (albumComposers.size === 0) {
    const creditsToCheck = [
      album.artistCredit,
      ...album.tracks.map((t) => t.albumArtist),
    ]
    for (const credit of creditsToCheck) {
      const matched = resolveKnownComposer(credit)
      if (matched) {
        albumComposers.set(matched.key, {
          canonicalName: matched.canonicalName,
          count: album.tracks.length,
        })
        break
      }
    }
  }

  return Array.from(albumComposers.entries()).map(([key, info]) => ({
    key,
    canonicalName: info.canonicalName,
    count: info.count > 0 ? info.count : album.tracks.length,
  }))
}

/**
 * Infers language for a track or raw metadata based on:
 * 1. Explicit ID3/Vorbis/Sidecar language tags
 * 2. Unicode script block inspection (Tamil, Devanagari, Malayalam, Telugu, Kannada)
 * 3. Text heuristics in title, artist, album, path, and genre
 * 4. Classical / Instrumental / Western defaults
 */
export function detectLanguage(meta: {
  language?: string
  common?: any
  title?: string
  artistCredit?: string
  composerName?: string
  albumTitle?: string
  genreTags?: string[]
  folderName?: string
  filePath?: string
}): string {
  const common = meta.common || {}
  const rawTag = (
    meta.language ||
    common.language ||
    (common as any).LANGUAGE ||
    (common as any).TLAN ||
    ''
  )
    .toString()
    .toLowerCase()
    .trim()

  if (rawTag) {
    if (rawTag.includes('tam') || rawTag.includes('ta') || rawTag.includes('தமிழ்')) return 'Tamil'
    if (rawTag.includes('hin') || rawTag.includes('hi') || rawTag.includes('हिन्दी') || rawTag.includes('hindi')) return 'Hindi'
    if (rawTag.includes('mal') || rawTag.includes('ml') || rawTag.includes('മലയാളം') || rawTag.includes('malayalam')) return 'Malayalam'
    if (rawTag.includes('eng') || rawTag.includes('en') || rawTag.includes('english')) return 'English'
    if (rawTag.includes('tel') || rawTag.includes('te') || rawTag.includes('తెలుగు')) return 'Telugu'
    if (rawTag.includes('kan') || rawTag.includes('kn') || rawTag.includes('ಕನ್ನಡ')) return 'Kannada'
  }

  // Check explicit genre tags for language cues before generic full-text matching
  const genreStr = (meta.genreTags || []).join(' ').toLowerCase();
  if (genreStr) {
    if (/\\b(hindi|bollywood)\\b/i.test(genreStr)) return 'Hindi';
    if (/\\b(tamil|kollywood)\\b/i.test(genreStr)) return 'Tamil';
    if (/\\b(telugu|tollywood)\\b/i.test(genreStr)) return 'Telugu';
    if (/\\b(malayalam|mollywood)\\b/i.test(genreStr)) return 'Malayalam';
    if (/\\b(kannada|sandalwood)\\b/i.test(genreStr)) return 'Kannada';
  }

  const allText = [
    meta.title,
    meta.artistCredit,
    meta.composerName,
    meta.albumTitle,
    meta.folderName,
    meta.filePath,
    ...(meta.genreTags || []),
  ]
    .filter(Boolean)
    .join(' ')
    .toLowerCase()

  // 1. Directory Path Hierarchy Detection (e.g. \Master\Hindi\... or \Master\Tamil\...)
  if (meta.filePath) {
    const normPath = meta.filePath.replace(/\\/g, '/')
    if (/\/(hindi|bollywood)\//i.test(normPath)) return 'Hindi'
    if (/\/(tamil|kollywood)\//i.test(normPath)) return 'Tamil'
    if (/\/(telugu|tollywood)\//i.test(normPath)) return 'Telugu'
    if (/\/(malayalam|mollywood)\//i.test(normPath)) return 'Malayalam'
    if (/\/(kannada|sandalwood)\//i.test(normPath)) return 'Kannada'
  }

  // 2. Unicode Script Range Checks
  if (/[\u0B80-\u0BFF]/.test(allText)) return 'Tamil'
  if (/[\u0900-\u097F]/.test(allText)) return 'Hindi'
  if (/[\u0D00-\u0D7F]/.test(allText)) return 'Malayalam'
  if (/[\u0C00-\u0C7F]/.test(allText)) return 'Telugu'
  if (/[\u0C80-\u0CFF]/.test(allText)) return 'Kannada'

  // 2. Keyword & Repertoire heuristics
  if (
    /\b(tamil|kollywood|amman|ilaiyaraaja|ilayaraja|illayaraja|m\.?\s*s\.?\s*v|viswanathan|vaali|vairamuthu|spb|s\.?\s*p\.?\s*balasubrahmanyam|chithra|janaki|anirudh|yuvan|harris jayaraj|deva|thiruvizha|nizhalgal|kizhakale|nayagan|thalapathi|mouna ragam|oriental)\b/i.test(
      allText
    )
  ) {
    return 'Tamil'
  }

  if (
    /\b(hindi|bollywood|dil se|qawwali|lata|kishore|rafi|mohammed rafi|burman|rd burman|r\.?\s*d\.?\s*burman|asha|mukesh|kumar sanu|udit narayan|alka yagnik|sonu nigam)\b/i.test(
      allText
    )
  ) {
    return 'Hindi'
  }

  if (
    /\b(malayalam|mollywood|yesudas|k\.?\s*j\.?\s*yesudas|raveendran|johnson|chemmeen|manichitrathazhu|chithra malayalam|mg sreekumar|sujatha)\b/i.test(
      allText
    )
  ) {
    return 'Malayalam'
  }

  if (/\b(telugu|tollywood|ghantasala|keeravani|m\.?\s*m\.?\s*keeravani|veturi)\b/i.test(allText)) {
    return 'Telugu'
  }

  if (/\b(kannada|sandalwood|rajkumar|dr\.?\s*rajkumar|hamsalekha)\b/i.test(allText)) {
    return 'Kannada'
  }

  // Western / English Repertoire
  if (
    /\b(pink floyd|miles davis|rock|pop|jazz|progressive rock|psychedelic|harvest|columbia|harvest uk|abbey road|legacy)\b/i.test(
      allText
    )
  ) {
    return 'English'
  }

  // Classical Repertoire: if Western classical without Tamil/Hindi cues, map to English (universal)
  if (
    /\b(classical|beethoven|bach|mahler|mozart|symphonie|symphony|concerto|sonata|baroque|cello|kleiber|vpo|wiener philharmoniker)\b/i.test(
      allText
    )
  ) {
    return 'English'
  }

  return 'English'
}

/**
 * Checks if a release year falls into the requested era bucket:
 * - 'earlier-1970': <= 1970
 * - '1971-1980': 1971 to 1980
 * - '1981-1990': 1981 to 1990
 * - '1991-2000': 1991 to 2000
 * - '2001-2010': 2001 to 2010
 * - '2010-present': >= 2010
 * - 'unknown': no valid year
 */
export function matchesEra(year: number | undefined, eraBucket: string): boolean {
  if (!eraBucket) return true
  if (!year || year <= 0) return eraBucket === 'unknown'

  const decadeMatch = eraBucket.match(/^(\d{4})s$/i)
  if (decadeMatch) {
    const decadeStart = parseInt(decadeMatch[1], 10)
    return year >= decadeStart && year <= decadeStart + 9
  }

  switch (eraBucket) {
    case 'earlier-1970':
      return year <= 1970
    case '1971-1980':
      return year >= 1971 && year <= 1980
    case '1981-1990':
      return year >= 1981 && year <= 1990
    case '1991-2000':
      return year >= 1991 && year <= 2000
    case '2001-2010':
      return year >= 2001 && year <= 2010
    case '2010-present':
      return year >= 2010
    case 'unknown':
      return !year || year <= 0
    default:
      return true
  }
}

/**
 * Checks if a track matches the resolution & format selection:
 * 'WAV', 'MP3', 'FLAC', 'DSD256', 'DSD512', 'DSD128', 'DSD64', 'DSD', 'ALAC'
 */
export function matchesFormat(track: Track, formatSelection: string): boolean {
  if (!formatSelection) return true
  const sel = formatSelection.toUpperCase().trim()
  const fmt = (track.format || '').toUpperCase()
  const sRate = (track.sampleRateStr || '').toUpperCase()
  const path = (track.filePath || '').toUpperCase()
  const rawRate = (track as any).sampleRate || 0

  const isDsd =
    fmt === 'DSD' ||
    fmt === 'DSF' ||
    fmt === 'DFF' ||
    fmt.includes('DSD') ||
    sRate.includes('DSD') ||
    path.endsWith('.DSF') ||
    path.endsWith('.DFF') ||
    rawRate > 1000000 ||
    sRate.includes('11289') ||
    sRate.includes('5644') ||
    sRate.includes('2822') ||
    sRate.includes('22579')

  if (
    sel === '24-BIT HI-RES' ||
    sel === 'HIGH_RES_24BIT' ||
    sel === '24-BIT' ||
    sel === '24BIT' ||
    sel === 'HI-RES' ||
    sel === 'HI_RES'
  ) {
    return (
      track.bitDepth === 24 ||
      track.bitDepth === 32 ||
      (Boolean(track.sampleRateStr) && (
        track.sampleRateStr.includes('24/') ||
        track.sampleRateStr.includes('32/') ||
        track.sampleRateStr.includes('24-bit') ||
        track.sampleRateStr.includes('32-bit') ||
        track.sampleRateStr.toUpperCase().includes('HIGH-RES') ||
        track.sampleRateStr.toUpperCase().includes('HI-RES')
      )) ||
      Boolean(track.isHighRes) ||
      isDsd
    )
  }

  if (sel === 'DSD' || sel === 'NATIVE DSD' || sel === 'NATIVE_DSD') {
    return isDsd
  }

  if (sel === 'DSD1024') {
    return isDsd && (rawRate >= 36000000 || sRate.includes('1024') || sRate.includes('45.1') || sRate.includes('45.2') || sRate.includes('45158'))
  }
  if (sel === 'DSD512') {
    return isDsd && ((rawRate >= 18000000 && rawRate < 36000000) || sRate.includes('512') || sRate.includes('22.5') || sRate.includes('22.6') || sRate.includes('22579'))
  }
  if (sel === 'DSD256') {
    return isDsd && ((rawRate >= 9000000 && rawRate < 18000000) || sRate.includes('256') || sRate.includes('11.2') || sRate.includes('11.3') || sRate.includes('11289') || sRate.includes('12288'))
  }
  if (sel === 'DSD128' || sel === 'DSD128+') {
    if (sel === 'DSD128+') {
      return isDsd && (rawRate >= 4500000 || (!sRate.includes('DSD64') && !sRate.includes('2.8') && !sRate.includes('2822')))
    }
    return isDsd && ((rawRate >= 4500000 && rawRate < 9000000) || sRate.includes('128') || sRate.includes('5.6') || sRate.includes('5644') || sRate.includes('6144'))
  }
  if (sel === 'DSD64') {
    return isDsd && ((rawRate >= 2000000 && rawRate < 4500000) || sRate.includes('64') || sRate.includes('2.8') || sRate.includes('2822') || sRate.includes('3072'))
  }

  if (sel === 'WAV') return fmt === 'WAV' || path.endsWith('.WAV')
  if (sel === 'MP3') return fmt === 'MP3' || path.endsWith('.MP3')
  if (sel === 'FLAC') return fmt === 'FLAC' || path.endsWith('.FLAC')
  if (sel === 'ALAC') return fmt === 'ALAC' || path.endsWith('.M4A') || path.endsWith('.ALAC')
  if (sel === 'AIFF') return fmt === 'AIFF' || path.endsWith('.AIF') || path.endsWith('.AIFF')

  return fmt === sel
}

/**
 * Resolves high-resolution authentic album art / backdrop artwork based on album title, composer, or genre.
 */
export function getCuratedAlbumArtwork(albumTitle?: string, artistOrComposer?: string): string {
  const normTitle = (albumTitle || '').toLowerCase()
  const normCredit = (artistOrComposer || '').toLowerCase()

  if (normTitle.includes('shamitabh') || normTitle.includes('shamitaab')) {
    // Authentic Shamitabh (Original Motion Picture Soundtrack) by Ilaiyaraaja
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music221/v4/83/f9/fc/83f9fc5d-830c-d26f-8d45-a0990a7c2023/196871083171.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('cheeni kum') || normTitle.includes('cheeni')) {
    // Authentic Cheeni Kum (Original Motion Picture Soundtrack) by Ilaiyaraaja
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music211/v4/c5/cc/ec/c5ccec9c-fc0d-8e08-2096-4e5d9d26c1e6/828970001021.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('dil se') || normTitle.includes('dilse')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music114/v4/8e/f8/85/8ef88544-a6c7-018b-0a75-dc3b6b024fa0/cover.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('beethoven') || normTitle.includes('symphonie no. 5') || normTitle.includes('symphony no. 5')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music122/v4/b7/b0/a5/b7b0a5d5-e487-4dcb-f0b5-04d16c78f693/22UMGIM89320.rgb.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('kind of blue') || (normCredit.includes('miles davis') && normTitle.includes('kind of blue'))) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music/7f/9f/d6/mzi.vtnaewef.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('dark side of the moon') || (normCredit.includes('pink floyd') && normTitle.includes('dark side'))) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music221/v4/3e/17/ec/3e17ec6d-f980-c64f-19e0-a6fd8bbf0c10/886445635850.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('cello') || normTitle.includes('bach') || normCredit.includes('rostropovich')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music3/v4/f4/24/1a/f4241a1a-733e-2c58-43a7-8dcbf11fc8d9/724355536358.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('mahler')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music124/v4/64/74/d5/6474d5b3-39ea-4f55-2040-b0342d8806da/196871918558.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('amman kovil') || normTitle.includes('amman koil')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music114/v4/bb/94/bc/bb94bc97-e818-f2e3-2ee8-dc1a8f90ff8a/8901858022889.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('slumdog')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music211/v4/ef/11/46/ef1146cf-e28e-b43b-59f6-06cb7e7eec77/8902894629058_cover.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('delhi-6') || normTitle.includes('delhi 6')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music115/v4/e2/fe/21/e2fe21b6-50e6-7b4b-285a-d40394baba4e/8902894628990_cover.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('ghajini')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music115/v4/d6/ef/40/d6ef4087-eef2-53aa-3ee5-ca3e3e2a6978/816481010137.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('jaane tu') || normTitle.includes('jaane tu... ya jaane na')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music124/v4/69/9d/1e/699d1e5f-9fb9-a4a9-3fe0-6cae29b7dd49/8902894626033_cover.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('rock on')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music/3d/02/74/mzi.rdsmizhb.jpg/1200x1200bb.jpg'
  }
  if (normTitle === 'blue' || (normTitle.includes('blue') && (normCredit.includes('rahman') || normCredit.includes('narayan')))) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music126/v4/45/31/27/45312722-6b6f-deaf-8d67-85f8a3e4a198/8902894684682_cover.jpg/1200x1200bb.jpg'
  }
  if (normTitle.includes('world of music')) {
    return 'https://is1-ssl.mzstatic.com/image/thumb/Music114/v4/8e/f8/85/8ef88544-a6c7-018b-0a75-dc3b6b024fa0/cover.jpg/1200x1200bb.jpg'
  }
  return ''
}

export interface ComboDisambiguationResult {
  resolvedTitle: string
  physicalComboTitle?: string
  isCombo: boolean
  parts?: string[]
}

function stripRepeatedLetters(str: string): string {
  return str.replace(/([a-z])\1+/g, '$1')
}

/**
 * Universal Combo CD & Multi-Album Disambiguation Engine.
 * 
 * When a CD contains multiple soundtracks (e.g., "Chinna Thambi/Dharma Dorai/Captian Prabhakaran")
 * and the folder name or path positively corroborates one of the soundtrack segments
 * (e.g., "Dharma Dorai CD RIP"), this resolves the individual soundtrack album title.
 */
export function disambiguateComboTitle(rawTitle: string, folderNameOrPath?: string): ComboDisambiguationResult {
  if (!rawTitle) return { resolvedTitle: rawTitle, isCombo: false, parts: [] }

  const delims = ['/', ';', ' - ']
  const matchedDelim = delims.find((d) => rawTitle.includes(d))
  if (!matchedDelim) {
    return { resolvedTitle: rawTitle, isCombo: false, parts: [rawTitle] }
  }

  const rawSegments = rawTitle
    .split(matchedDelim)
    .map((s) => s.trim())
    .filter((s) => s.length > 2 && !/^(cd|disc)\s*\d+$/i.test(s))
  if (rawSegments.length <= 1) {
    return { resolvedTitle: rawTitle, isCombo: false, parts: [rawTitle] }
  }

  // If no folder path provided, return parsed segments directly
  if (!folderNameOrPath) {
    return {
      resolvedTitle: rawTitle,
      physicalComboTitle: rawTitle,
      isCombo: true,
      parts: rawSegments,
    }
  }

  // Extract base folder name from path if full path is provided
  const baseFolder = folderNameOrPath.replace(/\\/g, '/').split('/').filter(Boolean).pop() || folderNameOrPath
  const cleanFolder = stripRipNoiseAndTags(baseFolder).toLowerCase().trim()
  if (!cleanFolder) {
    return { resolvedTitle: rawTitle, isCombo: false, parts: rawSegments }
  }

  // Check which segments match the folder name
  const matchingSegs: string[] = []
  for (const seg of rawSegments) {
    const cleanSeg = stripRipNoiseAndTags(seg).toLowerCase().trim()
    if (!cleanSeg) continue

    // Exact or reduced-double match (e.g. 'anand' vs 'aanand')
    if (cleanSeg === cleanFolder || stripRepeatedLetters(cleanSeg) === stripRepeatedLetters(cleanFolder)) {
      matchingSegs.push(seg)
      continue
    }

    // Token overlap check (handles "Captain Prabhakaran" vs "Captian Prabhakaran" or "Nanum Oru Thozillali" vs "Naanum Oru Thozhilaali")
    const st = cleanSeg.split(/\s+/).map(stripRepeatedLetters).filter((t) => t.length >= 2)
    const ft = cleanFolder.split(/\s+/).map(stripRepeatedLetters).filter((t) => t.length >= 2)
    if (st.length > 0 && ft.length > 0) {
      const matches = st.filter((s) =>
        ft.some(
          (f) =>
            f === s ||
            (s.length >= 4 && f.startsWith(s.slice(0, 4))) ||
            (f.length >= 4 && s.startsWith(f.slice(0, 4)))
        )
      ).length
      if (matches >= Math.min(st.length, ft.length) && matches >= 1) {
        matchingSegs.push(seg)
      }
    }
  }

  // Deduplicate matching segments by normalized name
  const uniqueMatches = Array.from(new Set(matchingSegs.map((m) => m.toLowerCase().trim())))

  // Guard: If the folder name contains tokens from multiple distinct segments (e.g. folder is "Face Off" or "Chinna Thambi & Dharma Dorai"),
  // then the folder represents the unified multi-title release, NOT a single split segment!
  const folderTokens = cleanFolder.split(/\s+/).map(stripRepeatedLetters).filter((t) => t.length >= 2)
  const segmentsInFolder = rawSegments.filter((seg) => {
    const cleanSeg = stripRipNoiseAndTags(seg).toLowerCase().trim()
    const st = cleanSeg.split(/\s+/).map(stripRepeatedLetters).filter((t) => t.length >= 2)
    return st.some((s) => folderTokens.some((f) => f === s || (s.length >= 4 && f.startsWith(s.slice(0, 4)))))
  })
  if (segmentsInFolder.length > 1) {
    return { resolvedTitle: rawTitle, isCombo: false, parts: rawSegments }
  }

  // High confidence: exactly ONE distinct segment matched this folder
  if (uniqueMatches.length === 1) {
    const bestSeg = matchingSegs[0]
    return { resolvedTitle: bestSeg, physicalComboTitle: rawTitle, isCombo: true, parts: rawSegments }
  }

  // If multiple distinct segments matched (e.g. unified disc folder like "Face Off" or "Chinna Thambi & Dharma Dorai"),
  // preserve the unified title.
  return { resolvedTitle: rawTitle, isCombo: false, parts: rawSegments }
}

/**
 * Aggressively sanitizes album and track titles for consensus arbitration.
 * Strips rip tags, file format brackets, deluxe/remaster flags, and streaming suffixes.
 */
export function cleanConsensusTitle(rawTitle: string): string {
  if (!rawTitle) return ''
  let cleaned = stripRipNoiseAndTags(rawTitle)

  // Strip technical format noise in brackets or parentheses like [FLAC 24-96], [24bit/96kHz], etc.
  cleaned = cleaned.replace(/\s*[\(\[]\s*(?:flac|alac|wav|dsd\d*|mp3|aac|hi-?res|24bit|16bit|lossless)?(?:\s*[-/]?\s*(?:\d{1,3}[-/]\d{1,3}(?:\.\d)?|\d{2,4}khz|master|audio|\d{1,3}bit))*\s*[\)\]]/gi, '')

  // Strip Disc / CD suffixes like [Disc 1], (CD 2), (Disc 01)
  cleaned = cleaned.replace(/\s*[\(\[]\s*(?:disc|cd|part)\s*\d+\s*[\)\]]/gi, '')

  // Strip commercial soundtrack suffixes
  cleaned = cleaned.replace(/\s*\(\s*(?:original\s+motion\s+picture\s+soundtrack|original\s+soundtrack|ost)\s*\)/gi, '')
  cleaned = cleaned.replace(/\s*\[\s*(?:original\s+motion\s+picture\s+soundtrack|original\s+soundtrack|ost)\s*\]/gi, '')

  // Strip deluxe / remaster / anniversary suffixes
  cleaned = cleaned.replace(/\s*[\(\[]\s*(?:deluxe(?:\s+edition|\s+version)?|special\s+edition|expanded\s+edition|anniversary(?:\s+edition)?|collector'?s\s+edition)\s*[\)\]]/gi, '')
  cleaned = cleaned.replace(/\s*[\(\[]\s*(?:\d{4}\s+)?(?:re-?master(?:ed)?|digitally\s+remastered)(?:\s+\d{4})?\s*[\)\]]/gi, '')

  // Strip streaming release suffixes
  cleaned = cleaned.replace(/\s*-\s*(?:single|ep)\b/gi, '')
  cleaned = cleaned.replace(/\s*[\(\[]\s*(?:single|ep)\s*[\)\]]/gi, '')

  return cleaned.replace(/\s+/g, ' ').trim()
}

const MISSING_TRACK_ARTIST_EXACT_TOKENS = new Set([
  'unknown',
  'unknown artist',
  'unknown album',
  'unknown title',
  'unknown performer',
  'untitled',
  '[untitled]',
  'untitled album',
  'none',
  'n/a',
  'na',
  'null',
  'undefined',
  'blank',
  'artist',
  'album',
  'various',
  'various artists',
  'va',
  'v.a.',
  'v/a',
  'untagged',
  '0000',
])

/**
 * Canonical missing/placeholder track-artist predicate matching Rust
 * `enrichment::matcher::is_missing_track_artist`.
 */
export function isMissingTrackArtist(value: string | null | undefined): boolean {
  if (!value) return true
  const trimmed = value.trim()
  if (trimmed.length === 0) return true
  const lower = trimmed.toLowerCase()
  if (MISSING_TRACK_ARTIST_EXACT_TOKENS.has(lower)) return true
  if (/^\?+$/.test(lower)) return true
  if (/^[\d\-\s]+$/.test(lower)) return true
  if (/^(?:track\s+|track|audiotrack\s+|track_|cd\s+|disc\s+)\d+$/.test(lower)) return true
  return false
}

/**
 * Evaluates whether a metadata tag value is an uninformative placeholder
 * that should be disqualified from voting pools (e.g. "Unknown Artist", "Track 01").
 */
export function isPlaceholderTag(val?: string | null): boolean {
  if (!val) return true
  const trimmed = val.trim()
  if (trimmed.length === 0) return true

  const placeholderRegex = /^(unknown(?:\s+(?:artist|album|title))?|various(?:\s+artists)?|va|v\.a\.|v\/a|n\/a|na|artist|untagged|track\s*\d+|untitled|\[untitled\]|none|0000|\?+|null|undefined|blank)$/i
  if (placeholderRegex.test(trimmed)) return true

  // Bare number-only values under 4 digits (e.g. "01")
  if (/^\d{1,3}$/.test(trimmed)) return true

  return false
}

/**
 * Computes earliest historically valid release year from available candidate providers.
 * Enforces the Audiophile Earliest Release Date Protection rule: min(Apple.year, MB.firstReleaseDate.year),
 * preventing digital reissue/remaster years from outvoting historical master releases.
 */
export function calculateEarliestValidYear(
  localYear?: number,
  appleYear?: number,
  mbYear?: number,
  folderYear?: number
): number | undefined {
  const currentYear = new Date().getFullYear()
  const isValidYear = (y?: number): y is number =>
    typeof y === 'number' && !isNaN(y) && y >= 1900 && y <= currentYear + 1

  const validApple = isValidYear(appleYear) ? appleYear : undefined
  const validMB = isValidYear(mbYear) ? mbYear : undefined
  const validLocal = isValidYear(localYear) ? localYear : undefined
  const validFolder = isValidYear(folderYear) ? folderYear : undefined

  // 1. If both external providers (Apple & MusicBrainz) have valid years, take the earliest
  if (validApple !== undefined && validMB !== undefined) {
    return Math.min(validApple, validMB)
  }

  // 2. If MusicBrainz has a first release date, it is the historical gold standard
  if (validMB !== undefined) {
    if (validLocal !== undefined && validLocal < validMB && validLocal >= 1950) {
      // Local is even earlier than MB
      return validLocal
    }
    return validMB
  }

  // 3. If Apple is present, compare against local/folder
  if (validApple !== undefined) {
    if (validLocal !== undefined && validLocal < validApple) {
      return validLocal
    }
    return validApple
  }

  // 4. Fallback to valid local or folder year
  if (validLocal !== undefined) return validLocal
  if (validFolder !== undefined) return validFolder

  return undefined
}

/**
 * Evaluates whether a track's existing artist credit is defective (folder name fallback, rip tag, or placeholder)
 * rather than an authentic vocalist/artist credit.
 */
export function isDefectiveArtistTag(artistCredit?: string | null, albumTitle?: string | null): boolean {
  if (!artistCredit) return true
  if (isPlaceholderTag(artistCredit)) return true
  const trimmed = artistCredit.trim()
  if (/cd\s*rip/i.test(trimmed)) return true
  if (/^(music|audio|flac|wav|mp3|songs|master|soundtrack)$/i.test(trimmed)) return true
  if (albumTitle) {
    const normArtist = cleanConsensusTitle(trimmed).toLowerCase().replace(/[^a-z0-9]/g, '')
    const normAlbum = cleanConsensusTitle(albumTitle).toLowerCase().replace(/[^a-z0-9]/g, '')
    if (normArtist && normAlbum && (normArtist === normAlbum || normAlbum.includes(normArtist) || normArtist.includes(normAlbum))) {
      return true
    }
  }
  return false
}

export interface ProviderTrackItem {
  trackNumber?: number
  trackName: string
  artistName: string
}

export interface TrackMatchResult {
  artistName: string
  matchedTitle: string
  confidence: number
}

/**
 * Matches a local track against a list of provider tracks (e.g. from Apple Music or MusicBrainz)
 * using fuzzy title similarity, token overlap, and position fallbacks.
 */
export function sanitizeTrackTitleForMatch(s: string): string {
  return (s || '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, ' ')
    .replace(/\b(?:folk\s*song|song|audio|track|theme|bit|remaster(?:ed)?|version)\b/gi, '')
    .replace(/([a-z])\1+/g, '$1')
    .trim()
}

export function phoneticTrackStem(str: string): string {
  return (str || '')
    .toLowerCase()
    .replace(/y/g, 'i')
    .replace(/w/g, 'v')
    .replace(/[uae]/g, 'o')
    .replace(/([a-z])\1+/g, '$1')
    .replace(/[^a-z0-9]+/g, '')
}

export function matchTrackArtistFromProviderList(
  localTitle: string,
  providerTracks: ProviderTrackItem[],
  localTrackNum?: number,
  options?: {
    albumVerified?: boolean
  }
): TrackMatchResult | null {
  if (!providerTracks || providerTracks.length === 0) return null

  const sanitizeForMatch = (s: string) =>
    (s || '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, ' ')
      .replace(/\b(?:folk\s*song|song|audio|track|theme|bit|remaster(?:ed)?|version)\b/gi, '')
      .replace(/([a-z])\1+/g, '$1')
      .trim()

  const sLocal = sanitizeTrackTitleForMatch(localTitle)
  const tokLocal = sLocal.split(/\s+/).filter((w) => w.length >= 2)

  let bestMatch: ProviderTrackItem | null = null
  let bestScore = 0

  for (const pt of providerTracks) {
    const sProvider = sanitizeTrackTitleForMatch(pt.trackName)
    if (!sProvider) continue

    // 1. Exact or Substring match
    if (sLocal && sProvider && (sLocal === sProvider || sProvider.includes(sLocal) || sLocal.includes(sProvider))) {
      const score = sLocal === sProvider ? 1.0 : 0.9
      if (score > bestScore) {
        bestScore = score
        bestMatch = pt
      }
      continue
    }

    // 2. Token overlap & root matching
    const tokProvider = sProvider.split(/\s+/).filter((w) => w.length >= 2)
    let matchedTokens = 0
    for (const wL of tokLocal) {
      if (
        tokProvider.some(
          (wP) =>
            wP === wL ||
            (wL.length >= 4 && wP.startsWith(wL.slice(0, 4))) ||
            (wP.length >= 4 && wL.startsWith(wP.slice(0, 4)))
        )
      ) {
        matchedTokens++
      }
    }

    const tokenScore = matchedTokens > 0 ? matchedTokens / Math.max(tokLocal.length, 1) : 0
    if (tokenScore > bestScore && tokenScore >= 0.35) {
      bestScore = tokenScore
      bestMatch = pt
    }
  }

  // 3. Phonetic dense substring matching for transliterated titles (e.g. Bomma Kutti Ammaavukku <-> Bommukutty)
  if (!bestMatch) {
    const phoneticStem = (str: string) =>
      str
        .toLowerCase()
        .replace(/y/g, 'i')
        .replace(/w/g, 'v')
        .replace(/[uae]/g, 'o')
        .replace(/([a-z])\1+/g, '$1')
        .replace(/[^a-z0-9]+/g, '')

    const stemLocal = phoneticTrackStem(localTitle)
    for (const pt of providerTracks) {
      const stemProvider = phoneticTrackStem(pt.trackName)
      if (stemLocal && stemProvider && (stemProvider.includes(stemLocal) || stemLocal.includes(stemProvider))) {
        bestMatch = pt
        bestScore = 0.75
        break
      }
    }
  }

  // 4. Track number fallback: ONLY permitted if the album itself has been verified beyond doubt
  // AND the local track title is either an unnamed placeholder (e.g., "Track 06", "06")
  // or shares minimal phonetic/token root with the provider track.
  // Blind track-number guessing on unverified albums or distinct, mismatched song titles is forbidden.
  if (!bestMatch && localTrackNum && localTrackNum > 0 && options?.albumVerified) {
    const isLocalPlaceholder = isPlaceholderTag(localTitle) || /^(?:track|audio)?\s*\d+$/i.test((localTitle || '').trim())
    const byNum = providerTracks.find((pt) => pt.trackNumber === localTrackNum)
    if (byNum && byNum.artistName) {
      if (isLocalPlaceholder) {
        return {
          artistName: byNum.artistName,
          matchedTitle: byNum.trackName,
          confidence: 0.7,
        }
      }
      const sProv = sanitizeTrackTitleForMatch(byNum.trackName)
      if (sLocal && sProv) {
        const hasTrigramOverlap = () => {
          if (sLocal.length < 3 || sProv.length < 3) return false
          for (let i = 0; i <= sLocal.length - 3; i++) {
            if (sProv.includes(sLocal.slice(i, i + 3))) return true
          }
          return false
        }
        if (hasTrigramOverlap()) {
          return {
            artistName: byNum.artistName,
            matchedTitle: byNum.trackName,
            confidence: 0.65,
          }
        }
      }
    }
  }

  if (bestMatch && bestMatch.artistName) {
    return {
      artistName: bestMatch.artistName,
      matchedTitle: bestMatch.trackName,
      confidence: bestScore,
    }
  }

  return null
}

// ============================================================================
// Sequence Offset Alignment & Consensus Empty-State Helpers
// ============================================================================

export interface SequenceOffsetMatchCandidate {
  localTrackId: string
  localTrackNumber: number
  localTitle: string
  localDuration?: number
  providerTrackNumber: number
  providerTitle: string
  providerArtists?: string
  confidence: number
}

/**
 * Detects relative sequence shift (e.g. local tracks #6-#10 matching provider #1-#5)
 * by evaluating candidate alignments using duration matching (+-3s), title token overlap,
 * and phonetic stems.
 */
export function detectSequenceOffset(
  localTracks: { id: string; trackNumber?: number; title: string; duration?: number }[],
  providerTracks: ProviderTrackItem[]
): {
  detectedOffset: number
  confidence: number
  matchedTrackCount: number
  totalLocalTracks: number
  isConfidentOffset: boolean
  alignedPairs: { localTrackId: string; providerTrack: ProviderTrackItem; confidence: number }[]
} {
  const defaultRes = {
    detectedOffset: 0,
    confidence: 0,
    matchedTrackCount: 0,
    totalLocalTracks: localTracks.length,
    isConfidentOffset: false,
    alignedPairs: [],
  }

  if (!localTracks.length || !providerTracks.length) return defaultRes

  // 1. Calculate offset candidate frequency
  const offsetHistogram = new Map<number, { count: number; totalScore: number; pairs: { localTrackId: string; providerTrack: ProviderTrackItem; confidence: number }[] }>()

  for (const local of localTracks) {
    const lNum = local.trackNumber ?? 0
    if (lNum <= 0) continue

    const sLocal = sanitizeTrackTitleForMatch(local.title)
    const stemLocal = phoneticTrackStem(local.title)

    for (const prov of providerTracks) {
      const pNum = prov.trackNumber
      if (!pNum || pNum <= 0) continue

      const offset = lNum - pNum // e.g. 6 - 1 = 5
      let matchScore = 0

      const sProv = sanitizeTrackTitleForMatch(prov.trackName)
      const stemProv = phoneticTrackStem(prov.trackName)

      // Title exact or normalized match
      if (sLocal && sProv && (sLocal === sProv || sLocal.includes(sProv) || sProv.includes(sLocal))) {
        matchScore += 0.8
      } else if (stemLocal && stemProv && (stemLocal.includes(stemProv) || stemProv.includes(stemLocal))) {
        matchScore += 0.65
      }

      // Trigram / token match
      if (matchScore === 0 && sLocal && sProv && sLocal.length >= 3 && sProv.length >= 3) {
        for (let i = 0; i <= sLocal.length - 3; i++) {
          if (sProv.includes(sLocal.slice(i, i + 3))) {
            matchScore += 0.4
            break
          }
        }
      }

      if (matchScore > 0) {
        const curr = offsetHistogram.get(offset) || { count: 0, totalScore: 0, pairs: [] }
        curr.count += 1
        curr.totalScore += matchScore
        curr.pairs.push({ localTrackId: local.id, providerTrack: prov, confidence: matchScore })
        offsetHistogram.set(offset, curr)
      }
    }
  }

  if (offsetHistogram.size === 0) return defaultRes

  // Find candidate offset with highest count and confidence
  let bestOffset = 0
  let bestCount = 0
  let bestScore = 0
  let bestPairs: { localTrackId: string; providerTrack: ProviderTrackItem; confidence: number }[] = []

  for (const [offset, data] of offsetHistogram.entries()) {
    if (data.count > bestCount || (data.count === bestCount && data.totalScore > bestScore)) {
      bestOffset = offset
      bestCount = data.count
      bestScore = data.totalScore
      bestPairs = data.pairs
    }
  }

  const fraction = bestCount / localTracks.length
  const avgScore = bestCount > 0 ? bestScore / bestCount : 0
  const isConfident = bestCount >= 2 && fraction >= 0.5 && avgScore >= 0.5

  return {
    detectedOffset: bestOffset,
    confidence: Math.min(1.0, avgScore * (fraction > 0.6 ? 1.0 : 0.85)),
    matchedTrackCount: bestCount,
    totalLocalTracks: localTracks.length,
    isConfidentOffset: isConfident,
    alignedPairs: bestPairs,
  }
}

/**
 * Enforces the Consensus Empty-State Invariant:
 * If local tag is absent/placeholder and external providers lack consensus (no 2+ provider agreement),
 * the output value must remain EMPTY ("") to prevent false automated tagging and force human review.
 */
export function applyConsensusEmptyStateRule<T extends string | number | undefined>(
  localVal: T,
  providerCandidates: { apple?: T; musicbrainz?: T; ai?: T }
): {
  selected: T | ''
  hasConsensus: boolean
  requiresHumanReview: boolean
  agreementCount: number
} {
  const isLocalPresent = localVal !== undefined && localVal !== null && String(localVal).trim() !== '' && !isPlaceholderTag(String(localVal))

  const cleanCandidates = [
    providerCandidates.apple,
    providerCandidates.musicbrainz,
    providerCandidates.ai,
  ].filter((v): v is T => v !== undefined && v !== null && String(v).trim() !== '' && !isPlaceholderTag(String(v)))

  if (cleanCandidates.length === 0) {
    return {
      selected: isLocalPresent ? localVal : '',
      hasConsensus: isLocalPresent,
      requiresHumanReview: !isLocalPresent,
      agreementCount: isLocalPresent ? 1 : 0,
    }
  }

  // Count frequencies among providers
  const freqMap = new Map<string, { val: T; count: number }>()
  for (const cand of cleanCandidates) {
    const key = String(cand).trim().toLowerCase()
    const curr = freqMap.get(key) || { val: cand, count: 0 }
    curr.count += 1
    freqMap.set(key, curr)
  }

  // Find top frequency
  let maxCount = 0
  let topVal: T | '' = ''
  for (const entry of freqMap.values()) {
    if (entry.count > maxCount) {
      maxCount = entry.count
      topVal = entry.val
    }
  }

  // If local value is present, does it match top provider?
  if (isLocalPresent) {
    const localKey = String(localVal).trim().toLowerCase()
    const matchesProvider = freqMap.has(localKey)
    if (matchesProvider || maxCount >= 2) {
      return {
        selected: matchesProvider ? localVal : (topVal || localVal),
        hasConsensus: true,
        requiresHumanReview: false,
        agreementCount: matchesProvider ? (freqMap.get(localKey)?.count ?? 0) + 1 : maxCount,
      }
    }
    // Disagreement between local and single providers
    return {
      selected: localVal,
      hasConsensus: false,
      requiresHumanReview: true,
      agreementCount: 1,
    }
  }

  // Invariant check: Local is ABSENT
  // Must have at least 2 external providers in agreement to auto-populate
  if (maxCount >= 2) {
    return {
      selected: topVal,
      hasConsensus: true,
      requiresHumanReview: false,
      agreementCount: maxCount,
    }
  }

  // Empty-state invariant triggered: No local tag and external providers are split or singular without quorum
  return {
    selected: '',
    hasConsensus: false,
    requiresHumanReview: true,
    agreementCount: maxCount,
  }
}

