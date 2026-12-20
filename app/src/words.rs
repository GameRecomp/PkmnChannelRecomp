// SPDX-License-Identifier: MIT
//! The menu's words in the game's languages.

/// In the order of [`crate::game::LANGUAGES`]: English, German, French, Spanish, Italian.
pub type Word = [&'static str; 5];

macro_rules! words {
    ($($name:ident: $en:literal, $de:literal, $fr:literal, $es:literal, $it:literal;)*) => {
        $(pub const $name: Word = [$en, $de, $fr, $es, $it];)*
        #[cfg(test)]
        const ALL: &[Word] = &[$($name),*];
    };
}

words! {
    NEED_DISC: "The game needs an image of your own disc.", "Das Spiel braucht ein Abbild deiner eigenen Disc.", "Le jeu a besoin d'une image de votre propre disque.", "El juego necesita una imagen de tu propio disco.", "Il gioco ha bisogno di un'immagine del tuo disco.";
    WHICH_DISC: "The European version (GPAP01), as .iso, .gcm or .gcz. Choose it, or drop it here.", "Die europäische Version (GPAP01) als .iso, .gcm oder .gcz. Wähle sie aus oder zieh sie hierher.", "La version européenne (GPAP01), en .iso, .gcm ou .gcz. Choisissez-la ou déposez-la ici.", "La versión europea (GPAP01), en .iso, .gcm o .gcz. Elígela o arrástrala aquí.", "La versione europea (GPAP01), in .iso, .gcm o .gcz. Sceglila o trascinala qui.";
    CHOOSE_DISC: "Choose ...", "Auswählen ...", "Choisir ...", "Elegir ...", "Scegli ...";
    DISC_IMAGE: "Disc image", "Disc-Abbild", "Image de disque", "Imagen de disco", "Immagine del disco";
    DISC_UNREADABLE: "This file cannot be read.", "Diese Datei kann nicht gelesen werden.", "Ce fichier est illisible.", "No se puede leer este archivo.", "Impossibile leggere questo file.";
    DISC_PACKED: "Images of this kind cannot be read: make an ISO of it first.", "Abbilder dieser Art können nicht gelesen werden: mach zuerst ein ISO daraus.", "Les images de ce type sont illisibles : convertissez-les d'abord en ISO.", "No se pueden leer imágenes de este tipo: conviértelas antes a ISO.", "Le immagini di questo tipo non si possono leggere: convertile prima in ISO.";
    DISC_OTHER: "This is not the disc of Pkmn Channel.", "Das ist nicht die Disc von Pkmn Channel.", "Ce n'est pas le disque de Pkmn Channel.", "Este no es el disco de Pkmn Channel.", "Questo non è il disco di Pkmn Channel.";
    DISC_VERSION: "Only the European version works so far, and this is another one.", "Bisher geht nur die europäische Version, und das ist eine andere.", "Seule la version européenne fonctionne pour l'instant, et celle-ci en est une autre.", "Por ahora solo funciona la versión europea, y esta es otra.", "Per ora funziona solo la versione europea, e questa è un'altra.";
    DISC_CHANGED: "The game on this disc was changed.", "Das Spiel auf dieser Disc wurde verändert.", "Le jeu de ce disque a été modifié.", "El juego de este disco ha sido modificado.", "Il gioco su questo disco è stato modificato.";
    NOT_TRANSLATED: "The game's code could not be translated.", "Der Code des Spiels konnte nicht übersetzt werden.", "Le code du jeu n'a pas pu être traduit.", "No se pudo traducir el código del juego.", "Non è stato possibile tradurre il codice del gioco.";
    NO_CODE: "This system lets no program translate the game. Get it from the converter page, with your image in it.", "Dieses System lässt kein Programm das Spiel übersetzen. Hol es dir auf der Konverterseite, mit deinem Abbild darin.", "Ce système n'autorise aucun programme à traduire le jeu. Obtenez-le sur la page du convertisseur, avec votre image dedans.", "Este sistema no permite que un programa traduzca el juego. Consíguelo en la página del conversor, con tu imagen incluida.", "Questo sistema non permette a un programma di tradurre il gioco. Scaricalo dalla pagina del convertitore, con la tua immagine dentro.";
    NO_DIALOG: "There is no dialog to choose a file here: drop it on the window.", "Hier gibt es keinen Dialog zur Auswahl: zieh die Datei auf das Fenster.", "Aucune boîte de dialogue disponible : déposez le fichier sur la fenêtre.", "No hay diálogo para elegir un archivo: arrástralo a la ventana.", "Nessuna finestra per scegliere un file: trascinalo su questa.";
    TRANSLATING: "The game is being made ready. This is done once.", "Das Spiel wird vorbereitet. Das geschieht nur einmal.", "Le jeu est en cours de préparation. Cela n'arrive qu'une fois.", "Se está preparando el juego. Solo ocurre una vez.", "Il gioco viene preparato. Succede una volta sola.";
    PICTURE: "Picture", "Bild", "Image", "Imagen", "Immagine";
    SOUND: "Sound", "Ton", "Son", "Sonido", "Audio";
    CONTROLS: "Controls", "Steuerung", "Commandes", "Controles", "Comandi";
    GAME: "Game", "Spiel", "Jeu", "Juego", "Gioco";
    FULLSCREEN: "Full screen", "Vollbild", "Plein écran", "Pantalla completa", "Schermo intero";
    SHAPE: "Format", "Format", "Format", "Formato", "Formato";
    RESOLUTION: "Resolution", "Auflösung", "Résolution", "Resolución", "Risoluzione";
    SMOOTH: "Smooth small textures", "Kleine Texturen glätten", "Lisser les petites textures", "Suavizar texturas pequeñas", "Ammorbidisci texture piccole";
    ANISOTROPIC: "Anisotropic filtering", "Anisotrope Filterung", "Filtrage anisotrope", "Filtrado anisotrópico", "Filtro anisotropico";
    ANTIALIASING: "Antialiasing", "Kantenglättung", "Anticrénelage", "Antialiasing", "Antialiasing";
    RATE: "Pictures a second", "Bilder pro Sekunde", "Images par seconde", "Imágenes por segundo", "Immagini al secondo";
    UNLIMITED: "unlimited", "unbegrenzt", "illimité", "sin límite", "illimitate";
    VSYNC: "VSync", "VSync", "VSync", "VSync", "VSync";
    SPEED: "Show speed", "Tempo anzeigen", "Afficher la vitesse", "Mostrar velocidad", "Mostra velocità";
    FPS: "Show FPS", "FPS anzeigen", "Afficher les FPS", "Mostrar los FPS", "Mostra gli FPS";
    SURROUND: "Surround sound", "Surround sound", "Surround sound", "Surround sound", "Surround sound";
    VOLUME: "Volume", "Lautstärke", "Volume", "Volumen", "Volume";
    BACKGROUND: "In the background", "Im Hintergrund", "En arrière-plan", "En segundo plano", "In secondo piano";
    RUNS: "keep playing", "weiterspielen", "continuer", "seguir", "continua";
    SILENT: "silent", "stumm", "muet", "en silencio", "muto";
    PAUSED: "pause", "pausieren", "pause", "pausar", "pausa";
    MOUSE: "Mouse moves the hand", "Maus bewegt die Hand", "La souris guide la main", "El ratón mueve la mano", "Il mouse muove la mano";
    DEAD_ZONE: "Stick dead zone", "Totzone der Sticks", "Zone morte des sticks", "Zona muerta de sticks", "Zona morta degli stick";
    RUMBLE: "Rumble", "Vibration", "Vibrations", "Vibración", "Vibrazione";
    LANGUAGE: "Language", "Sprache", "Langue", "Idioma", "Lingua";
    LANGUAGE_LATER: "Language (from the title on)", "Sprache (ab dem Titelbild)", "Langue (dès l'écran titre)", "Idioma (desde el título)", "Lingua (dal titolo)";
    LIKE_SYSTEM: "system", "System", "système", "sistema", "sistema";
    AUTOMATIC: "automatic", "automatisch", "automatique", "automática", "automatica";
    BY_WINDOW: "automatic", "automatisch", "automatique", "automático", "automatico";
    ON: "on", "an", "oui", "sí", "sì";
    OFF: "off", "aus", "non", "no", "no";
    KEYBOARD: "Keyboard", "Tastatur", "Clavier", "Teclado", "Tastiera";
    GAMEPAD: "Gamepad", "Gamepad", "Manette", "Mando", "Gamepad";
    PRESS_IT: "press ...", "drücken ...", "appuyez ...", "pulsa ...", "premi ...";
    STICK: "Stick", "Stick", "Stick", "Stick", "Stick";
    C_STICK: "C stick", "C-Stick", "Stick C", "Stick C", "Stick C";
    CROSS: "Cross", "Steuerkreuz", "Croix", "Cruz", "Croce";
    UP: "up", "hoch", "haut", "arriba", "su";
    DOWN: "down", "runter", "bas", "abajo", "giù";
    LEFT: "left", "links", "gauche", "izquierda", "sinistra";
    RIGHT: "right", "rechts", "droite", "derecha", "destra";
    RESUME: "Continue", "Weiter", "Reprendre", "Continuar", "Riprendi";
    DEFAULTS: "Reset page", "Seite zurücksetzen", "Réinitialiser", "Restablecer", "Ripristina";
    QUIT: "Quit", "Beenden", "Quitter", "Salir", "Esci";
    REALLY: "Really quit?", "Wirklich beenden?", "Vraiment quitter ?", "¿Salir de verdad?", "Uscire davvero?";
    UNSAVED: "What is not saved in the game is lost.", "Was im Spiel nicht gespeichert ist, geht verloren.", "Ce qui n'est pas sauvegardé dans le jeu sera perdu.", "Se perderá lo que no esté guardado en el juego.", "Ciò che non è salvato nel gioco andrà perso.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn none_is_missing() {
        assert!(super::ALL.iter().flatten().all(|w| !w.trim().is_empty()));
    }
}
