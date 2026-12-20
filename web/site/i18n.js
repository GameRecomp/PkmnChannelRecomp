// SPDX-License-Identifier: MIT
// The page's texts in the game's languages: the browser's, or English; `?lang=` chooses one.

const LANGUAGES = ['en', 'de', 'fr', 'es', 'it'];
/* In that order. `{}` is for what a text is about. */
const TEXTS = {
  lede: [
    'Pkmn Channel for the GameCube as a native program, from an image of your own disc.',
    'Pkmn Channel für den GameCube als natives Programm, aus einem Abbild deiner eigenen Disc.',
    'Pkmn Channel pour GameCube en programme natif, à partir d\'une image de votre propre disque.',
    'Pkmn Channel para GameCube como programa nativo, a partir de una imagen de tu propio disco.',
    'Pkmn Channel per GameCube come programma nativo, da un\'immagine del tuo disco.',
  ],
  local: [
    'Everything happens in this browser tab: your image is read and translated here. Nothing is uploaded, and this site has nothing of the game.',
    'Alles geschieht in diesem Browser-Tab: dein Abbild wird hier gelesen und übersetzt. Nichts wird hochgeladen, und diese Seite enthält nichts vom Spiel.',
    'Tout se passe dans cet onglet : votre image est lue et traduite ici. Rien n\'est envoyé, et ce site ne contient rien du jeu.',
    'Todo ocurre en esta pestaña: tu imagen se lee y se traduce aquí. No se sube nada, y este sitio no contiene nada del juego.',
    'Tutto avviene in questa scheda: la tua immagine viene letta e tradotta qui. Nulla viene caricato, e questo sito non contiene nulla del gioco.',
  ],
  step_system: [
    'Your system',
    'Dein System',
    'Votre système',
    'Tu sistema',
    'Il tuo sistema',
  ],
  macos: [
    'Apple silicon and Intel',
    'Apple-Chips und Intel',
    'Puces Apple et Intel',
    'Chips de Apple e Intel',
    'Chip Apple e Intel',
  ],
  step_disc: [
    'Your disc image',
    'Dein Disc-Abbild',
    'Votre image de disque',
    'Tu imagen de disco',
    'La tua immagine del disco',
  ],
  disc: [
    'The European version (GPAP01), as .iso, .gcm or .gcz.',
    'Die europäische Version (GPAP01) als .iso, .gcm oder .gcz.',
    'La version européenne (GPAP01), en .iso, .gcm ou .gcz.',
    'La versión europea (GPAP01), en .iso, .gcm o .gcz.',
    'La versione europea (GPAP01), in .iso, .gcm o .gcz.',
  ],
  choose: [
    'Choose …',
    'Auswählen …',
    'Choisir …',
    'Elegir …',
    'Scegli …',
  ],
  drop: [
    'Or drop it anywhere on this page.',
    'Oder zieh es irgendwo auf diese Seite.',
    'Ou déposez-la n\'importe où sur cette page.',
    'O arrástrala a cualquier parte de esta página.',
    'O trascinala in un punto qualsiasi di questa pagina.',
  ],
  step_get: [
    'Get it',
    'Holen',
    'Obtenir',
    'Obtener',
    'Ottieni',
  ],
  convert: [
    'Convert',
    'Umwandeln',
    'Convertir',
    'Convertir',
    'Converti',
  ],
  convert_note: [
    'a ZIP with the program, your image and the translated code. It starts right away.',
    'ein ZIP mit dem Programm, deinem Abbild und dem übersetzten Code. Es startet sofort.',
    'un ZIP avec le programme, votre image et le code traduit. Il démarre aussitôt.',
    'un ZIP con el programa, tu imagen y el código traducido. Arranca al instante.',
    'uno ZIP con il programma, la tua immagine e il codice tradotto. Si avvia subito.',
  ],
  alone: [
    'Program only',
    'Nur das Programm',
    'Programme seul',
    'Solo el programa',
    'Solo il programma',
  ],
  alone_note: [
    'small, with nothing of the game. It asks for your image when it starts and translates the code itself.',
    'klein und ohne etwas vom Spiel. Es fragt beim Start nach deinem Abbild und übersetzt den Code selbst.',
    'petit, sans rien du jeu. Il demande votre image au démarrage et traduit le code lui-même.',
    'pequeño, sin nada del juego. Pide tu imagen al arrancar y traduce el código por sí mismo.',
    'piccolo, senza nulla del gioco. Chiede la tua immagine all\'avvio e traduce il codice da sé.',
  ],
  progress: [
    'Progress',
    'Fortschritt',
    'Progression',
    'Progreso',
    'Avanzamento',
  ],
  done: [
    'Done',
    'Fertig',
    'Terminé',
    'Listo',
    'Fatto',
  ],
  yours: [
    'The file holds your copy of the game: it is for you alone, not to be passed on.',
    'Die Datei enthält deine Kopie des Spiels: sie ist nur für dich und nicht zum Weitergeben.',
    'Le fichier contient votre copie du jeu : il est pour vous seul et ne doit pas être transmis.',
    'El archivo contiene tu copia del juego: es solo para ti, no para compartirlo.',
    'Il file contiene la tua copia del gioco: è solo per te, non va distribuito.',
  ],
  footer: [
    'An unofficial fan project, not affiliated with Nintendo, The Pkmn Company, Creatures, GAME FREAK or Ambrella.',
    'Ein inoffizielles Fanprojekt ohne Verbindung zu Nintendo, The Pkmn Company, Creatures, GAME FREAK oder Ambrella.',
    'Un projet de fans non officiel, sans lien avec Nintendo, The Pkmn Company, Creatures, GAME FREAK ou Ambrella.',
    'Un proyecto de fans no oficial, sin relación con Nintendo, The Pkmn Company, Creatures, GAME FREAK ni Ambrella.',
    'Un progetto amatoriale non ufficiale, non affiliato a Nintendo, The Pkmn Company, Creatures, GAME FREAK o Ambrella.',
  ],
  source: [
    'Source code',
    'Quellcode',
    'Code source',
    'Código fuente',
    'Codice sorgente',
  ],
  looking: [
    'Looking at it …',
    'Wird angesehen …',
    'Examen en cours …',
    'Examinando …',
    'Controllo in corso …',
  ],
  good: [
    'This is the game.',
    'Das ist das Spiel.',
    'C\'est bien le jeu.',
    'Este es el juego.',
    'È il gioco giusto.',
  ],
  bad_packed: [
    'An image as {} cannot be read: make an ISO of it first.',
    'Ein Abbild als {} kann nicht gelesen werden: mach zuerst ein ISO daraus.',
    'Une image {} est illisible : convertissez-la d\'abord en ISO.',
    'No se puede leer una imagen {}: conviértela antes a ISO.',
    'Un\'immagine {} non si può leggere: convertila prima in ISO.',
  ],
  bad_other: [
    'This is not the disc of Pkmn Channel. {}',
    'Das ist nicht die Disc von Pkmn Channel. {}',
    'Ce n\'est pas le disque de Pkmn Channel. {}',
    'Este no es el disco de Pkmn Channel. {}',
    'Questo non è il disco di Pkmn Channel. {}',
  ],
  bad_version: [
    'Only the European version works so far, and this is another one ({}).',
    'Bisher geht nur die europäische Version, und das ist eine andere ({}).',
    'Seule la version européenne fonctionne pour l\'instant, et celle-ci en est une autre ({}).',
    'Por ahora solo funciona la versión europea, y esta es otra ({}).',
    'Per ora funziona solo la versione europea, e questa è un\'altra ({}).',
  ],
  bad_changed: [
    'The game on this disc was changed.',
    'Das Spiel auf dieser Disc wurde verändert.',
    'Le jeu de ce disque a été modifié.',
    'El juego de este disco ha sido modificado.',
    'Il gioco su questo disco è stato modificato.',
  ],
  bad_unreadable: [
    'This file cannot be read: {}',
    'Diese Datei kann nicht gelesen werden: {}',
    'Ce fichier est illisible : {}',
    'No se puede leer este archivo: {}',
    'Impossibile leggere questo file: {}',
  ],
  translated: [
    'The code translated ({})',
    'Code übersetzen ({})',
    'Traduction du code ({})',
    'Traducción del código ({})',
    'Traduzione del codice ({})',
  ],
  read: [
    'The image read',
    'Abbild lesen',
    'Lecture de l\'image',
    'Lectura de la imagen',
    'Lettura dell\'immagine',
  ],
  no_program: [
    'There is no program for this system here',
    'Hier gibt es kein Programm für dieses System',
    'Aucun programme pour ce système ici',
    'Aquí no hay programa para este sistema',
    'Qui non c\'è un programma per questo sistema',
  ],
  no_worker: [
    'The converter cannot be started in this browser.',
    'Der Konverter lässt sich in diesem Browser nicht starten.',
    'Le convertisseur ne peut pas démarrer dans ce navigateur.',
    'El conversor no puede iniciarse en este navegador.',
    'Il convertitore non può avviarsi in questo browser.',
  ],
  save: [
    'Save',
    'Speichern:',
    'Enregistrer',
    'Guardar',
    'Salva',
  ],
  image_known: [
    'The image is complete and unchanged.',
    'Das Abbild ist vollständig und unverändert.',
    'L\'image est complète et inchangée.',
    'La imagen está completa y sin cambios.',
    'L\'immagine è completa e non modificata.',
  ],
  image_unknown: [
    'The image is not quite as the disc is (shortened or damaged, perhaps). The game may work all the same.',
    'Das Abbild ist nicht genau wie die Disc (vielleicht gekürzt oder beschädigt). Das Spiel kann trotzdem laufen.',
    'L\'image n\'est pas identique au disque (raccourcie ou abîmée, peut-être). Le jeu peut fonctionner malgré tout.',
    'La imagen no es idéntica al disco (quizá recortada o dañada). El juego puede funcionar igualmente.',
    'L\'immagine non è identica al disco (forse accorciata o danneggiata). Il gioco può funzionare comunque.',
  ],
  after_windows: [
    'Unpack it and start pkmnchannel.exe. Windows may warn of an unknown program: More info, Run anyway.',
    'Entpacken und pkmnchannel.exe starten. Windows warnt vielleicht vor einem unbekannten Programm: Weitere Informationen, Trotzdem ausführen.',
    'Décompressez-le et lancez pkmnchannel.exe. Windows peut signaler un programme inconnu : Informations complémentaires, Exécuter quand même.',
    'Descomprímelo e inicia pkmnchannel.exe. Windows puede avisar de un programa desconocido: Más información, Ejecutar de todas formas.',
    'Estrai lo ZIP e avvia pkmnchannel.exe. Windows può segnalare un programma sconosciuto: Ulteriori informazioni, Esegui comunque.',
  ],
  after_linux: [
    'Unpack it and start pkmnchannel. If it does not start, make it executable: chmod +x pkmnchannel',
    'Entpacken und pkmnchannel starten. Falls es nicht startet, ausführbar machen: chmod +x pkmnchannel',
    'Décompressez-le et lancez pkmnchannel. S\'il ne démarre pas, rendez-le exécutable : chmod +x pkmnchannel',
    'Descomprímelo e inicia pkmnchannel. Si no arranca, hazlo ejecutable: chmod +x pkmnchannel',
    'Estrai lo ZIP e avvia pkmnchannel. Se non parte, rendilo eseguibile: chmod +x pkmnchannel',
  ],
  after_macos: [
    'Unpack it and open pkmnchannel. It is not notarized: the first time, allow it under System Settings, Privacy & Security.',
    'Entpacken und pkmnchannel öffnen. Es ist nicht notarisiert: beim ersten Mal unter Systemeinstellungen, Datenschutz & Sicherheit erlauben.',
    'Décompressez-le et ouvrez pkmnchannel. Il n\'est pas notarisé : la première fois, autorisez-le dans Réglages Système, Confidentialité et sécurité.',
    'Descomprímelo y abre pkmnchannel. No está notarizado: la primera vez, permítelo en Ajustes del Sistema, Privacidad y seguridad.',
    'Estrai lo ZIP e apri pkmnchannel. Non è autenticato: la prima volta, consentilo in Impostazioni di Sistema, Privacy e sicurezza.',
  ],
};

const wanted = [new URLSearchParams(location.search).get('lang'), ...navigator.languages];
const language = wanted.map((l) => l?.slice(0, 2).toLowerCase()).find((l) => LANGUAGES.includes(l)) || 'en';

export const text = (name, about = '') => TEXTS[name][LANGUAGES.indexOf(language)].replace('{}', () => about).trim();

/* The elements name their text. */
export function translatePage() {
  document.documentElement.lang = language;
  for (const e of document.querySelectorAll('[data-i18n]')) e.textContent = text(e.dataset.i18n);
}
