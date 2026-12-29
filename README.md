# Orbit

Orbit montre ce qui se passe dans un PC Windows 11 : processeur, carte graphique, mémoire, disques, réseau, écrans, périphériques. Les mesures sont lues et gardées sur la machine, sans compte ni serveur.

La version 4 est une réécriture complète en Rust d'[Orbit pour Windows](https://github.com/carlxwj/orbit-windows), qui tournait avec Electron. Il reste un seul fichier `.exe` d'environ 10 Mo.

![Accueil d'Orbit avec des données de démonstration](docs/accueil.png)

## Installer

1. Télécharger `Orbit.exe` depuis la [dernière version](https://github.com/carlxwj/orbit-rust/releases/latest).
2. Le lancer. Il n'y a rien à installer.

L'exe n'est pas signé : Windows peut afficher un avertissement SmartScreen au premier lancement. L'empreinte SHA-256 est donnée avec chaque version.

## Ce qu'on y trouve

- **Accueil et Performances** : les courbes en direct, avec minimum, moyenne et maximum.
- **Matériel, Écrans, Stockage, Réseau, Audio, Périphériques** : le détail de chaque élément.
- **Diagnostics** : les points à surveiller, avec la mesure et le seuil qui les expliquent.
- **Performance Lab** : enregistrer une session, comparer deux sessions, exporter en JSON, CSV ou HTML.
- **Historique** : une heure de mesures, si on l'active.
- **Cartographie** : ce qui est relié à quoi, d'après Windows.
- **Installation** : cocher des applis parmi 255, les installer à la suite avec winget, et garder la liste dans un fichier pour la rouvrir après un formatage.
- **Optimisation** : 93 réglages Windows (jeux, démarrage, bureau, publicité, vie privée, mises à jour, réseau), chacun avec son effet et son risque. Les éteindre remet l'état d'avant.
- **Entretien** : réparer Windows, nettoyer, retirer les applis fournies avec Windows, changer de DNS, ajouter des fonctions comme WSL ou Hyper-V, ouvrir les outils de Windows.
- **Concentration** : un minuteur avec notification.

![Courbes de performances](docs/performances.png)

![Cartographie des composants](docs/cartographie.png)

## Quand une donnée manque

Orbit affiche « Non disponible » plutôt qu'un zéro ou une estimation. C'est le cas de la température du processeur, que Windows ne donne pas sans pilote : elle apparaît seulement si LibreHardwareMonitor est lancé avec son serveur web (menu Options, Remote Web Server, Run). Température, fréquences, consommation et ventilateur de la carte graphique viennent du pilote NVIDIA ou AMD ; les cartes Intel ne sont pas encore lues.

Orbit n'installe aucun pilote et fonctionne sans droits administrateur. Windows demande votre accord pour un point de restauration, pour les réglages d'Optimisation qu'il protège, pour la plupart des réparations et pour certaines applis de la page Installation.

Les listes d'applis et une partie des réglages viennent de [WinUtil](https://github.com/christitustech/winutil), [CrapFixer](https://github.com/builtbybel/CrapFixer) et [Win-Tweak](https://github.com/minosh-aluthge/win-Tweak), tous sous licence MIT.

## Consommation

Mesurée sur un Ryzen 7 5700X, fenêtre de 1280 × 820 : environ 1,5 % d'un cœur fenêtre ouverte, 0 % fenêtre réduite, 30 à 60 Mo de mémoire.

Le processeur dessine l'interface par défaut. L'option `--gpu` confie ce travail à la carte graphique, mais sur la carte AMD de test le pilote occupait alors un cœur entier tant que la fenêtre était visible.

## Compiler

Il faut Windows 11, une version récente de [Rust](https://rustup.rs) (testé avec la 1.99) et les outils C++ de Visual Studio.

```powershell
cargo build --release
cargo test --lib
```

Les captures de cette page viennent de données inventées :

```powershell
cargo test captures -- --ignored
```

| Dossier | Contenu |
| --- | --- |
| `src/native` | Lectures Windows |
| `src/engine.rs` | Collecte, historique, minuteur, labo |
| `src/diagnostics` | Règles, statistiques, cartographie |
| `src/ui` | Interface |
| `vendor/rust-glass` | Copie modifiée de [rust-glass](https://github.com/MasterKPG/rust-glass) (MIT ou Apache 2.0), qui dessine l'interface |

## Licence

Le code d'Orbit est visible mais aucune licence d'utilisation n'est accordée pour l'instant. Les bibliothèques tierces gardent la leur : voir [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
