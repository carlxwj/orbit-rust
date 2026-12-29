# rust-glass 0.4.0, copie locale

D'après [MasterKPG/rust-glass, commit 92ca11a5](https://github.com/MasterKPG/rust-glass/tree/92ca11a5902f4804cac4dda4d287b0f44c18914d/crates/rust-glass).
Licences d'origine MIT et Apache 2.0 conservées à côté de ce fichier.

Ce qui change par rapport à l'original :

- navigation au clavier possible sans anneau de focus, et statistiques de fond oubliées au changement de thème ;
- curseurs, segments, interrupteurs et onglets : la position suit le point saisi et l'événement de relâchement ;
- fenêtre sans décorations, réveil fenêtre cachée, rendu logiciel sous Windows ;
- icônes de matériel (`Cpu` à `Orbit` dans `icon.rs`) et cartes sombres translucides (`card` dans `ui.rs`).
