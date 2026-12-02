# Fuck LoL

MOBA 5v5 en 3D : trois lanes, une jungle entre les lanes, des creeps, des objectifs. Inspiré de League of Legends, avec ses propres mécaniques. Priorité du projet : un **serveur irréprochable** (autoritatif, rejouable, testé).

*Fuck LoL est un nom de travail.*

## Statut

Le monorepo est initialisé. Il n'y a pas encore de code de jeu.

| Existe aujourd'hui | Prévu, pas encore créé |
|---|---|
| Projet Unity dans `client/` | Crates Rust du serveur (voir plus bas) |
| Workspace Cargo vide dans `server/` | Définition des messages dans `protocol/` |
| Dossiers `protocol/`, `content/`, `infra/` (vides) | Données de jeu dans `content/` |
| | Docker et CI |

Le suivi des tâches est dans Notion, projet « Fuck LoL - Gestion de projet », onglet Tasks. Le reste du jalon M0 : sim-core, protocole réseau, client Unity qui interpole un champion, navmesh, bot client headless, replays.

## Principes à respecter

Ces règles structurent tout le projet. Les enfreindre casse les replays, la sécurité ou le déterminisme.

1. **Le serveur est l'arbitre.** Le client envoie des *intentions* (« aller en X », « lancer le sort 2 sur la cible Y »), jamais un état. Le serveur valide tout : portée, cooldown, mana, collisions.
2. **Le fog of war est appliqué par le serveur.** Il n'envoie pas les entités qu'une équipe ne voit pas. C'est la seule défense contre le maphack.
3. **`sim-core` est pur et déterministe.** Les mêmes entrées donnent toujours le même résultat, sur n'importe quelle machine. Donc : aucune entrée/sortie, aucune horloge système, **aucun flottant** (virgule fixe), un PRNG initialisé avec un seed par match, aucune itération sur une `HashMap` (utiliser `IndexMap` ou `BTreeMap`), un seul thread, un tick fixe à 30 Hz.
4. **Une seule source de vérité par sujet.** Les messages réseau sont définis dans `protocol/`. Les valeurs de jeu (stats, sorts, cooldowns) sont dans `content/`. Ne jamais les mettre uniquement dans Unity : le serveur ne peut pas les lire.
5. **Le client ne décide de rien d'important.** Il affiche, capte les entrées, interpole les positions et prédit le mouvement du joueur pour que le jeu reste réactif. Le serveur corrige.
6. **Un match = un processus serveur.** Un plantage n'affecte pas les autres matchs.
7. **Les fichiers générés ne s'éditent jamais à la main.** On modifie la source (`protocol/`) et on régénère.

## Stack

| Élément | Choix |
|---|---|
| Client | Unity 6000.6.11f1, C#, rendu URP 17.6, Input System 1.20.1 |
| Serveur | Rust, workspace Cargo (resolver 3) |
| Réseau | UDP avec couche fiable. Choix de la lib à valider par un prototype |
| Sérialisation des messages | À trancher (Protobuf envisagé) |
| Données | PostgreSQL et Redis, plus tard |
| Déploiement | Docker, puis Kubernetes et Agones, plus tard |
| Gestion de projet | Notion |

Les décisions d'architecture sont consignées dans la page Notion « Décisions d'architecture (ADR) ». Les choix Rust, Unity et tick fixe y sont encore « Proposée ». La prédiction côté client et le transport réseau sont « À trancher ».

## Structure du dépôt

```
fuck-lol/
  client/     projet Unity (rendu, entrées, interface)
  server/     workspace Cargo (simulation et serveur de jeu)
  protocol/   définition des messages client <-> serveur
  content/    données de jeu partagées
  infra/      Docker, déploiement
```

### `client/`

Projet Unity. Ouvrir ce dossier avec Unity Hub. Le client reçoit l'état du serveur, l'affiche et envoie les intentions du joueur. Il ne contient aucune règle de gameplay décisive.

### `server/`

Workspace Cargo, aujourd'hui sans membre. Les crates prévus :

| Crate | Rôle |
|---|---|
| `sim-core` | Règles du jeu. Pur, déterministe, sans réseau |
| `protocol` | Types Rust générés depuis `protocol/` |
| `game-server` | Boucle de tick à 30 Hz et réseau, héberge `sim-core` |
| `bot-client` | Client sans interface, pour les tests de charge et de désync |
| `replay-tool` | Rejoue un match depuis son seed et ses inputs |
| `gateway`, `matchmaker` | Services autour des matchs, plus tard |

Règle de dépendance : `game-server` dépend de `sim-core`, jamais l'inverse. Pour ajouter un crate, créer son dossier dans `server/` puis l'ajouter à `members` dans `server/Cargo.toml`.

### `protocol/`

Les messages échangés sur le réseau, écrits une fois dans un format neutre. Un outil génère le code Rust (dans `server/`) et le code C# (dans `client/Assets/`).

- Client vers serveur : intentions (déplacement, lancer de sort).
- Serveur vers client : snapshots d'état, événements, connexion.

### `content/`

Les valeurs du jeu en fichiers texte (RON, TOML ou JSON) : champions, sorts, creeps, camps de jungle. Le serveur les lit pour calculer, le client pour afficher. Le navmesh exporté depuis la scène Unity ira dans `content/map/`, parce que le serveur calcule les trajets.

`content/` est versionné avec le code serveur : un replay doit se rejouer avec les valeurs du moment du match.

### `infra/`

`Dockerfile`, `docker-compose.yml` (serveur, PostgreSQL, Redis) et plus tard le déploiement. Les workflows de CI vont dans `.github/workflows/`, pas ici.

## Démarrage

Prérequis :
- Unity Hub et l'éditeur **6000.6.11f1**.
- Rust stable via `rustup`. La version 1.91.1 a été utilisée. Le `resolver = "3"` demande Rust 1.85 ou plus.

Client : ouvrir `client/` dans Unity Hub.

Serveur :

```bash
cd server
cargo build
```

Le workspace est vide pour l'instant, il n'y a rien à compiler.

## Replays et versions

Un replay se compose de trois éléments : le seed du hasard, la liste des inputs `(tick, joueur, commande)` et la version de la simulation. Conséquences :

- Chaque version publiée de `sim-core` doit rester rejouable (archiver les builds par patch).
- Le serveur calcule un checksum de l'état tous les N ticks pour détecter un désync.
- Un test de replay « golden » doit tourner en CI. Il échoue si une modification change le résultat.

## Conventions de travail

- `main` reste toujours stable. La protection de la branche est à configurer sur l'hébergeur.
- Branches de travail : `feature/xxx` et `fix/xxx`.
- Chaque pull request est relue par l'autre développeur avant le merge.
- Une PR = un sujet, petite et testée.
- Commits courts, à l'impératif.
- Langue du code, des commits et des noms de branches : anglais.

## Git et fichiers générés

- `client/.gitignore` exclut les dossiers générés par Unity (`Library/`, `Temp/`, `Logs/`, `UserSettings/`, fichiers `.csproj` et `.slnx`). Ne commitez jamais `Library/`, il pèse plusieurs Go.
- Versionnez toujours les fichiers `.meta` d'Unity avec leurs assets.
- Le `.gitignore` racine exclut les fichiers `._*` et `.DS_Store` créés par macOS.
- Git LFS n'est pas encore configuré. À activer avant d'ajouter des assets lourds (textures, modèles, audio).

## Documentation

La documentation vit dans Notion, projet « Fuck LoL - Gestion de projet », onglet Docs :

- Vision & game design
- Décisions d'architecture (ADR)
- Conventions & workflow
- Design des champions et des sorts
- Équilibrage
- Bugs & désyncs
- Glossaire (tick, snapshot, désync, navmesh, etc.)
- Infra & déploiement
- Art & assets
- Notes de réunion

La documentation technique qui doit évoluer avec le code (architecture, protocole réseau) est à écrire dans ce dépôt, en Markdown, et non dans Notion.
