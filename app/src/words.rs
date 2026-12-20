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
    PICTURE: "Picture", "Bild", "Image", "Imagen", "Immagine";
    SOUND: "Sound", "Ton", "Son", "Sonido", "Audio";
    CONTROLS: "Controls", "Steuerung", "Commandes", "Controles", "Comandi";
    GAME: "Game", "Spiel", "Jeu", "Juego", "Gioco";
    FULLSCREEN: "Full screen", "Vollbild", "Plein écran", "Pantalla completa", "Schermo intero";
    SHAPE: "Format", "Format", "Format", "Formato", "Formato";
    RESOLUTION: "Resolution", "Auflösung", "Résolution", "Resolución", "Risoluzione";
    SMOOTH: "Smooth small textures", "Kleine Texturen glätten", "Lisser les petites textures", "Suavizar texturas pequeñas", "Ammorbidisci texture piccole";
    SPEED: "Show speed", "Tempo anzeigen", "Afficher la vitesse", "Mostrar velocidad", "Mostra velocità";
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
