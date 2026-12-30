import english from "../../dictionary/english.json" with { type: "json" };

// The desktop loads this module once, the first time autocorrect is needed.
// Names and acronyms can rule out a correction without becoming suggestions.
const words = new Set(english.words.join(" ").split(" "));
const keep = new Set(english.keep.join(" ").split(" "));

// A few short, ambiguous or multi-letter mistakes have a known correction.
// These also handle missing apostrophes such as "dont".
const exceptions = new Map(Object.entries({
  actualy: "actually",
  addres: "address",
  adn: "and",
  adress: "address",
  adresses: "addresses",
  aer: "are",
  aginst: "against",
  apointment: "appointment",
  becase: "because",
  becaus: "because",
  befor: "before",
  belive: "believe",
  busines: "business",
  calendr: "calendar",
  cna: "can",
  colleage: "colleague",
  collegue: "colleague",
  colud: "could",
  commited: "committed",
  couldnt: "couldn't",
  definetly: "definitely",
  didnt: "didn't",
  diferent: "different",
  doesnt: "doesn't",
  dont: "don't",
  especialy: "especially",
  fomr: "from",
  foward: "forward",
  graet: "great",
  happend: "happened",
  hasnt: "hasn't",
  havent: "haven't",
  hte: "the",
  htis: "this",
  hwo: "how",
  im: "I'm",
  imediately: "immediately",
  importent: "important",
  invoce: "invoice",
  isnt: "isn't",
  ive: "I've",
  maintainance: "maintenance",
  mesage: "message",
  mispeled: "misspelled",
  mispeling: "misspelling",
  mispelled: "misspelled",
  mispelling: "misspelling",
  neccesary: "necessary",
  occurance: "occurrence",
  oru: "our",
  oyu: "you",
  plase: "please",
  pleae: "please",
  plese: "please",
  posible: "possible",
  possable: "possible",
  propably: "probably",
  realy: "really",
  reccomend: "recommend",
  recive: "receive",
  recived: "received",
  reciving: "receiving",
  repy: "reply",
  restraunt: "restaurant",
  schedual: "schedule",
  shoud: "should",
  shouldnt: "shouldn't",
  somthing: "something",
  sory: "sorry",
  speling: "spelling",
  teh: "the",
  theyre: "they're",
  tommorow: "tomorrow",
  upate: "update",
  wasnt: "wasn't",
  wednsday: "Wednesday",
  wendesday: "Wednesday",
  wensday: "Wednesday",
  weve: "we've",
  wher: "where",
  wich: "which",
  wierd: "weird",
  wih: "with",
  wiht: "with",
  woud: "would",
  wouldnt: "wouldn't",
  wsa: "was",
  wthi: "with",
  youre: "you're",
  youve: "you've",
  yuo: "you",
}));

function correction(typed: string) {
  if (words.has(typed) || keep.has(typed)) return;
  const known = exceptions.get(typed);
  if (known || typed.length < 4) return known;

  // Look up edits of this word, never scan the dictionary while typing.
  // Adjacent swaps and repeated keys are stronger evidence than a letter
  // added, lost or mistyped: "recieve" should become "receive", not "relieve".
  const matches = new Set<string>();
  function consider(word: string) {
    if (words.has(word)) matches.add(word);
  }
  for (let i = 0; i + 1 < typed.length; i++) {
    const a = typed[i];
    const b = typed[i + 1];
    consider(typed.slice(0, i) + (a === b ? a : b + a) + typed.slice(i + 2));
  }

  // Short words have too many near neighbours. For longer ones, try all
  // single letters, including a missing letter at either end.
  if (!matches.size && typed.length >= 5) {
    for (let i = 0; i <= typed.length; i++) {
      const left = typed.slice(0, i);
      const right = typed.slice(i);
      const rest = right.slice(1);
      if (right) consider(left + rest);
      for (const letter of "abcdefghijklmnopqrstuvwxyz") {
        consider(left + letter + right);
        if (right) consider(left + letter + rest);
      }
      if (matches.size > 1) return;
    }
  }
  if (matches.size === 1) return matches.values().next().value;
}

/** The word ending at the caret, in one text node or the subject. Keep any closing punctuation. */
export function correctionAt(text: string, caret: number) {
  if (caret < text.length && !/\s/.test(text[caret])) return null;
  // Require the whole token. No parts of addresses, URLs, paths, @mentions or identifiers.
  const prefix = text.slice(Math.max(0, caret - 48), caret);
  const match = /(?:^|\s)[("“‘\[]*([A-Z]?[a-z]+)([.!"”’?)\]]*)$/.exec(prefix);
  if (!match || (match.index === 0 && caret > prefix.length)) return null;
  const [, typed, punctuation] = match;
  const start = caret - typed.length - punctuation.length;
  const capitalized = /^[A-Z]/.test(typed);
  // A name after a greeting might not be in any English dictionary.
  if (capitalized && /^(?:hi|dear|hey|hello)\s+$/i.test(text.slice(0, start))) return null;
  const word = correction(typed.toLowerCase());
  if (!word) return null;
  const fixed = capitalized ? word[0].toUpperCase() + word.slice(1) : word;
  return { start, replacement: fixed + punctuation };
}
