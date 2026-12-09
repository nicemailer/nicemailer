# NiceMailer : l'interface terminal (TUI)

*Version du 2026-12-09 (mise à jour après la revue et l'alignement sur `master`)*

## 1. Objet

`nicemailer-tui` est le troisième client de personne du noyau, après l'app et le CLI : une interface plein écran dans un terminal, écrite en Rust avec ratatui. Elle reprend les fonctions de base de l'app (thème geek) : la liste des mails, leur lecture, leur traitement (déplacement, Quarantine), la réponse.

Ce document fixe les décisions, le périmètre de la v1 et le plan de travail en phases livrables. Il est destiné à l'agent qui réalise la fonction ; chaque phase se termine par du code testé, documenté et fusionnable.

Documents de référence : `architecture.md` (sections 2 à 4, crate `nm-tui`), `ui.md` (liste, lecture, Quarantine, sélecteur d'attributs, dossiers virtuels), `raccourcis.md` (contextes, actions, menus), `dossiers.md` (déplacements, cibles proposées, annulation), `reponse.md` et `brouillons.md` (réponse), `evenements.md` (événements, rattrapage), `mise-a-jour.md` (maintenance), `docs/geek-ui.md`, `docs/thread-display.md`, `docs/folder-workflow.md`, `docs/contract.md`.

## 2. Principes

1. **Un client fin.** Aucune règle métier dans la TUI : le dossier d'une conversation, les cibles d'un déplacement, la décision sur l'expéditeur, le correspondant d'une ligne, la citation d'une réponse, la lecture des adresses viennent du noyau. Si une règle manque au contrat, elle s'ajoute au noyau (et à `docs/contract.md`), jamais à la TUI. Exceptions délimitées, qui sont des règles de présentation déjà portées par l'app : la règle « lu après une seconde » et le choix du mail suivant après une sortie de liste (`ui.md`, « Lecture » ; `AppModel.successor`).
2. **Même modèle mental que l'app.** Mêmes touches d'une lettre, mêmes menus (`;` `@` `m` `v` `f`), même squelette (colonnes `v1` `v2` `v3`, liste sur une ou trois lignes), même barre de statut. Quelqu'un qui connaît le thème geek se sert de la TUI sans lire d'aide.
3. **Fluidité.** Rien ne bloque le dessin : toute I/O est asynchrone, toute liste est paginée, seul ce qui est visible est dessiné. Objectifs mesurés en phase 1 : premier affichage de la liste en moins de 150 ms après `hello` sur une base de 100 000 conversations (`make bench` sert de base) ; une touche de navigation redessine en moins de 16 ms.
4. **Robustesse.** Le terminal est toujours rendu dans son état d'origine (sortie normale, erreur, panique, signal). Une perte du noyau n'est pas une sortie : la TUI le dit et se reconnecte. Aucune frappe de l'utilisateur n'est perdue (section 8.5).
5. **Anglais seul.** Comme le CLI : textes, aide, messages et erreurs en anglais. La localisation viendra plus tard ; les chaînes sont regroupées dans un module (`strings.rs`) pour la préparer, sans catalogue en v1.

## 3. Décisions

| Sujet | Décision | Raison |
| --- | --- | --- |
| Client du socket | Nouvelle crate `nm-client`, asynchrone (tokio), partagée | La TUI doit recevoir les événements pendant qu'elle dessine ; un seul code pour `hello`, la vérification du noyau, la maintenance et la reconnexion. |
| Livraison | Binaire séparé `nicemailer-tui`, crate `nm-tui`, identifiant de signature `eu.nicemailer.tui`, source `tui` au `hello` | Conforme à `architecture.md` ; le CLI n'embarque ni ratatui ni crossterm. `Source::Tui` et ses droits existent déjà (`nm-daemon/src/rights.rs`, `signing.rs`). |
| Rédaction | Écran de réponse dans la TUI pour De, À, Cc, Cci, Objet, rangement ; le corps est écrit dans `$VISUAL` / `$EDITOR` | L'utilisateur garde son éditeur ; les en-têtes profitent des suggestions du noyau. |
| Clavier | Les touches de `keymap.toml` (`keymap_get`), `cmd-` traduit en `alt-` | Mêmes touches que l'app sans configuration de plus ; `alt-` passe dans presque tous les terminaux et ne collisionne avec aucune touche par défaut de type `ctrl-`. |
| Corps des mails | Texte et segments du noyau ; HTML ouvert dans le navigateur sur demande (en local) | Pas de seconde conversion HTML hors du noyau. |
| Disposition | Squelette du thème geek | Principe 2. |
| Couleurs | Palette ANSI 16 du terminal, plus gras, atténué, inversé | Lisible dans tout terminal, suit le thème de l'utilisateur, aucune détection clair / sombre. |
| Usage | Terminal du Mac et session SSH sur ce Mac | Les actions qui ouvrent quelque chose sur l'écran du Mac sont réservées au local (section 9). |
| Souris | Aucune en v1 | Clavier d'abord ; la sélection de texte native du terminal reste disponible sans touche de plus. |
| Langue | Anglais seul | Comme le CLI. |
| Tests | Tests unitaires (état pur, FakeCore, instantanés du rendu) et scénarios scriptés contre un vrai noyau | Même exigence que l'app (CLAUDE.md, « Testing the app »). |

## 4. Périmètre de la v1

### Inclus

- **Liste** : dossier, vue unifiée « all » et comptes (`@`), menu `;` avec les dossiers virtuels (Work, All Mail, Everything), colonne des dossiers (`v3`), liste sur une ou trois lignes (`v l`), pagination, mise à jour en direct.
- **Lecture** : conversation avec ses messages repliés ou dépliés (`expanded`), segments (citations masquées dépliables), en-têtes, avertissement d'usurpation (`auth_suspect`), pièces jointes listées.
- **Traitement** : menu de déplacement `m` et ses cibles (`dossiers.md`, « Cibles proposées »), touches directes de la Quarantine, confirmation d'un expéditeur suspect, marques et actions groupées, annulation `z`, lu / non lu `u` `U`, drapeau `I`, règle « lu après une seconde ».
- **Recherche et filtres** : recherche plein texte `/`, sélecteur d'attributs `f`.
- **Pièces jointes reçues** : ouvrir (local), enregistrer.
- **Réponse** : `r` (à tous), `R` (à l'expéditeur), `F` (transférer), `c` (nouveau mail), envoi avec le rangement par défaut, envoi après choix du rangement, choix du compte d'envoi, annulation de l'envoi pendant le délai, brouillons (fermeture dans Drafts, réouverture, abandon et restauration).
- **Aide** `?` : les touches en vigueur dans le contexte actif, avec leur traduction terminal.

### Exclu de la v1

Joindre des fichiers à un envoi ; le mode mis en forme (HTML) des brouillons ; l'IA (`v` menu IA, panneau, suggestions) ; tags et groupes (affichés en lecture seule dans les lignes et l'en-tête, sans `t` ni `g`) ; écrans Contacts, Historique, Tags, Groupes ; images distantes ; désabonnement ; Préférences et ajout de compte (le CLI le fait) ; réglage de la largeur de la liste (`docs/todo.md`) ; souris ; localisation ; `mark_viewed` (absent du contrat : à ajouter au noyau, plus tard, pour l'app et la TUI ensemble).

Une touche de l'app liée à une action exclue est sans effet dans la TUI ; la barre de statut dit « Not available in the terminal yet ». L'aide ne la montre pas.

## 5. Architecture

### 5.1 Crates

```
crates/
├── nm-client/   client async du socket (nouveau)       dépend de nm-api, nm-signing
└── nm-tui/      binaire nicemailer-tui (nouveau)        dépend de nm-client, nm-api
```

`nm-tui` ne dépend ni de `nm-core`, ni de `nm-store`, ni de `nm-engine` (`architecture.md`, principe 1). Une règle dont elle aurait besoin passe par le contrat.

### 5.2 `nm-client`

Reprend, en asynchrone, ce que fait `Client` de `crates/nm-cli/src/main.rs` :

- connexion au socket du dossier de données (`--data-dir`, sinon le fichier `data-dir` du dossier par défaut, comme le CLI) ;
- **vérification du noyau avant tout envoi** (`nm_signing::peer_audit_token`, `verify_core`), comme le CLI ;
- `hello` avec `protocol_version` et la source déclarée (`tui` ici, `cli` pour le CLI) ;
- appels typés : `async fn call<P: Serialize, R: DeserializeOwned>(&self, method: &'static str, params: P) -> Result<R, ClientError>`, le nom de méthode venant toujours d'une constante `nm_api::method` ; plusieurs appels en vol sur une même connexion, réponses rangées par `id` ;
- **flux d'événements** : `subscribe` avec `since`, un `tokio::sync::mpsc::Receiver<Event>` borné ; à la reconnexion, `since` = dernier numéro reçu ; `ResyncRequired` ou un trou dans les numéros remonte au client, qui recharge (`evenements.md`) ;
- **maintenance** : `MAINTENANCE` (1003) et la ligne de fermeture sans `id` deviennent `ClientError::Maintenance(why)` ; une reprise toutes les secondes est proposée par une fonction `connect_waiting` (`mise-a-jour.md`, section 5 : « TUI : message d'attente, nouvelle tentative toutes les secondes ») ;
- **noyau absent** : l'erreur dit comment le démarrer (`nicemailer core start`, ou `make core` en développement) ; démarrer le noyau par launchd est laissé à une option explicite, `nicemailer-tui --start-core`, qui réutilise la logique de `core_agent.rs` déplacée dans `nm-client` ;
- erreurs typées (`ClientError`) qui gardent `code`, `message` et `data` du JSON-RPC, avec les raisons `nm_api::reason`.

Le CLI garde son client synchrone jusqu'à la phase 7, qui le fait passer par `nm-client` (une façade bloquante, `nm_client::blocking`, sur un runtime tokio à un thread). Le délai de 30 s par appel (section 10) est celui de la TUI : la façade du CLI attend sans délai, comme le CLI l'a toujours fait (une sonde d'un serveur lent, un ramasse-miettes du stockage brut, une exécution d'IA dépassent 30 s). `nm-client` écrit les requêtes d'un client dans l'ordre où il les émet (le noyau répond aux méthodes ordonnées d'une connexion dans l'ordre de lecture) et transmet toutes les notifications, même celles d'un noyau plus récent (`nicemailer watch` les imprime telles quelles).

### 5.3 `nm-tui` : boucle et état

Une architecture de type Elm, pour que toute la logique soit testable sans terminal ni noyau :

- `State` : tout ce qui est affiché (vue, dossier, liste paginée, sélection, marques, conversation ouverte, menus, réponse en cours, messages de la barre).
- `Input` : une touche, un redimensionnement, un événement du noyau, une réponse à un appel, un tic d'horloge.
- `update(&mut State, Input) -> Vec<Effect>` : **fonction pure**, sans I/O.
- `Effect` : un appel au noyau (méthode et paramètres), un minuteur (la seconde de lecture, la pause de l'envoi), l'ouverture de l'éditeur, l'ouverture d'un fichier, une copie OSC 52.
- `view(&State, &mut Frame)` : le dessin ratatui, sans état propre.
- La boucle principale (`tokio::select!`) reçoit les touches (crossterm `EventStream`), les événements du noyau, les réponses et les minuteurs, appelle `update`, exécute les effets dans des tâches, puis dessine. Un seul dessin par tour de boucle, et seulement si `State` a changé.
- Le trait `Core` (les méthodes du contrat utilisées) a deux implémentations : `nm_client::Client` et `FakeCore` (tests). Les réponses arrivent toujours comme `Input`, jamais de manière synchrone : les tests jouent l'ordre réel.

Chaque réponse porte le numéro de la requête qui l'a produite ; une réponse périmée (la liste d'un dossier quitté, la conversation d'un mail déjà quitté) est ignorée.

### 5.4 Terminal

- crossterm, écran alternatif, mode brut, curseur masqué hors des champs.
- **Restauration garantie** : un garde (`Drop`) et un crochet de panique rétablissent le terminal avant d'écrire l'erreur ; `SIGTERM`, `SIGHUP` aussi. `ctrl-z` suspend (`SIGTSTP`) après avoir rendu le terminal et le reprend au retour (`SIGCONT`), comme vim, sauf si `keymap.toml` lie `ctrl-z`.
- **Améliorations clavier** : si le terminal les accepte (`supports_keyboard_enhancement`), la TUI active `DISAMBIGUATE_ESCAPE_CODES` : `esc` répond sans délai et des touches comme `ctrl-i` et Tab se distinguent. Sans elles, la TUI fonctionne quand même (section 6.3).
- **Taille minimale** : 60 × 15. En dessous, l'écran dit seulement « Terminal too small (60×15 minimum) » ; rien n'est perdu, l'état reprend à l'agrandissement.
- Largeurs mesurées en colonnes d'affichage (`unicode-width`) : accents, emoji et CJK ne décalent pas les colonnes ; un texte coupé finit par `…`.

### 5.5 État mémorisé

Les choix de disposition (colonnes, une ou trois lignes, position de la barre de statut) sont gardés dans `tui-state.json`, à côté du fichier `data-dir` du dossier par défaut. Écriture atomique (fichier temporaire puis `rename`) ; un fichier illisible donne les valeurs par défaut, sans erreur. Ce n'est pas un réglage : rien dans `config.toml`.

## 6. Clavier

### 6.1 Source des touches

La TUI appelle `keymap_get` au démarrage et à chaque événement `KeymapChanged`, et applique les contextes et les menus qu'elle reçoit, avec la même recherche que l'app : contexte le plus précis, puis ses parents (`raccourcis.md`, section 5.1). Les contextes utilisés par la v1 : `everywhere`, `normal`, `mail`, `quarantine`, `menu_navigation`, `picker`, `line_edit`, `choice`, `compose`.

Si `keymap_get` signale une erreur, le noyau garde les touches précédentes ; la TUI affiche son `error` dans la barre de statut une fois, comme l'app.

### 6.2 Traduction pour le terminal

Un terminal ne reçoit pas ⌘. La traduction est une fonction pure de `nm-tui` (`keys::to_terminal`), appliquée à chaque liaison reçue :

1. `cmd-` devient `alt-` : `cmd-enter` → `alt-enter`, `cmd-esc` → `alt-esc`, `cmd-a` → `alt-a`, `cmd-shift-enter` → `alt-shift-enter`, `cmd-alt-f` → `alt-f`.
2. **Collision** : si la touche traduite est déjà liée dans le même contexte (ou si deux traductions tombent sur la même touche), la liaison native gagne et la traduite est retirée. Exemple : `cmd-left` (`line.start`) deviendrait `alt-left`, déjà `line.word_left` : `line.start` garde `ctrl-a` et `home`. Les collisions sont calculées une fois, testées, et listées par `nicemailer-tui --keys` (section 6.4).
3. Une touche qu'un terminal sans améliorations ne peut pas distinguer (voir 6.3) est gardée, mais marquée « needs a modern terminal » dans l'aide.
4. **Réservées** : `esc` revient en arrière, comme dans l'app. `cmd-q` devient `alt-q` (quitter). `ctrl-c` n'est pas un signal en mode brut : il garde sa liaison de l'app (`sender.card`, exclue en v1 car Contacts n'est pas dans le terminal), tandis que `ctrl-y` (`sender.copy`) copie l'adresse de l'expéditeur. Quitter se fait par `alt-q` partout, et par `q` dans le contexte `normal` (décidé le 2026-11-26). `q` n'y est lié à rien par défaut : il n'existe que dans `menu.move` (`move.quarantine`), où un menu ouvert le prend avant `normal`. C'est l'action `app.quit`, liée à `q` dans `normal` au catalogue de `raccourcis.md` (section 6.1). Dans l'app, `cmd-q` reste la touche de quitter et `q` y est sans effet. Dans une ligne de saisie ou dans la réponse, `q` est du texte.
5. Les touches écrites `alt-…` dans `keymap.toml` s'appliquent telles quelles.

**macOS et Option** : dans Terminal.app et iTerm2, `alt-a` n'arrive comme Alt que si « Use Option as Meta key » est coché ; sinon, la touche Option tape `å`. Au premier lancement dans un terminal où un caractère typique d'Option arrive sans modificateur juste après une touche `alt-` attendue, la TUI ne devine rien ; elle affiche en permanence, dans l'aide, une ligne qui explique le réglage pour Terminal, iTerm2, Ghostty, WezTerm et kitty (`docs/tui.md`).

### 6.3 Touches ambiguës sans améliorations clavier

Sans le protocole de kitty, un terminal envoie les mêmes octets pour certaines paires : `ctrl-i` et `ctrl-tab` comme Tab ; `ctrl-m`, `shift-enter` et `ctrl-enter` comme Entrée, et donc `alt-shift-enter` comme `alt-enter` ; `ctrl-h` et `shift-backspace` comme ⌫ ; tout `ctrl-shift-<lettre>` comme `ctrl-<lettre>` ; `shift-space` comme espace ; `alt-esc` comme Échap. `ctrl-j` et Entrée restent distincts (vérifié en phase 0 : crossterm lit `0x0A` comme `ctrl-j` en mode brut). La règle : l'autre touche gagne ; l'action perd cette touche dans ce terminal, et l'aide la marque (seulement dans un tel terminal). Un test couvre chaque paire.

Conséquence pour la réponse : dans Terminal.app, `alt-shift-enter` (choisir le rangement puis envoyer) arrive comme `alt-enter` et envoie avec le rangement par défaut. L'écran de réponse a donc un champ « After » (après l'Objet) où Entrée choisit le rangement sans envoyer ; `docs/tui.md` le dit.

### 6.4 Afficher les touches

- Les touches s'affichent dans la notation de `keymap.toml` (`alt-enter`, `ctrl-d`), pas avec les symboles du Mac : un terminal par SSH n'est pas forcément sur un Mac.
- `?` ouvre l'aide du contexte actif (touches et actions, triées comme dans l'app).
- `nicemailer-tui --keys` imprime les touches en vigueur après traduction, avec les collisions retirées et les touches ambiguës, puis quitte (utile au support et aux tests).

## 7. Écrans

### 7.1 Squelette

Comme le thème geek (`docs/geek-ui.md`, « Layout ») :

- `v1` : liste seule ; Entrée ouvre le mail en plein écran (marqué lu aussitôt), `j` / `k` passent au suivant / précédent, Échap revient à la liste.
- `v2` (par défaut) : liste à gauche (un tiers de la largeur en une ligne, un quart en trois lignes), lecteur à droite, séparés par un filet vertical.
- `v3` : colonne des dossiers en plus, à gauche, titrée par la vue (`all` ou le compte).
- `v l` : une ligne par mail en colonnes, ou trois lignes (personne et date ; sujet, dossier, nombre ; début du dernier message atténué), comme l'app.
- Largeur de la liste : en v1, toujours la largeur standard de la présentation (un tiers en une ligne, un quart en trois lignes, `docs/geek-ui.md`), sans réglage. `v r` (`view.reset_columns_width`) n'a donc rien à faire et sa ligne n'apparaît pas dans le menu, comme dans l'app quand la largeur est déjà la standard. Le réglage au clavier (un mode « resize » ouvert par `v w`) est prévu après la v1 (`docs/todo.md`, « Resizing the list from the keyboard »).
- **Barre de statut**, en bas par défaut (`v s` : haut, masquée, bas) : compte (`@`, avec plusieurs comptes), dossier (`;`), marques (« 3 marked »), messages à droite, rappel `?`. En Quarantine, les cibles et leurs touches à l'extrémité droite (`ui.md`, « Quarantine »).

### 7.2 Liste

- Une ligne : point non lu, date, correspondant (champ `correspondent`, avec `→` atténué si `last_is_mine`), trombone, sujet et tags (lecture seule), dossier (dans les vues qui mélangent les dossiers), nombre de messages, drapeau. Colonnes de largeur fixe pour les icônes, comme `RowLayout`.
- En Quarantine : silhouette ou engrenage selon `correspondent_kind`, place vide sans verdict (`ui.md`, « Quarantine »).
- Couleurs ANSI : non lu en gras avec le point en jaune ; drapeau en rouge clair (pas d'orange en ANSI 16) ; atténué (`DIM`) pour le dossier, le nombre et la ligne d'aperçu ; sélection en vidéo inverse ; marques par un `▌` en couleur d'accent (bleu) dans la marge. Rien ne repose sur la seule couleur : un terminal monochrome reste utilisable (point `●`, drapeau `⚑`, marque `▌`).
- **Pagination** : `list_threads` avec `cursor` et `limit` = hauteur visible × 3 ; la page suivante est demandée quand la sélection arrive à moins d'une hauteur de la fin. Les lignes reçues sont gardées tant que le dossier ne change pas ; au-delà de 5 000 lignes, les plus éloignées de la sélection sont oubliées et redemandées au besoin.
- Navigation : `j` `k`, `ctrl-d` `ctrl-u`, `g` / `G` ou équivalents de l'app (début, fin), selon le catalogue.
- À l'ouverture d'une liste, le premier mail est sélectionné. Quand le mail sélectionné quitte la liste, la sélection va au mail suivant encore présent, jamais en tête (`docs/geek-ui.md`, `AppModel.successor`). Cette fonction est écrite en pur et testée sur les mêmes cas que celle de l'app.

### 7.3 Lecteur

- En-tête de la conversation : sujet, dossier (et compte dans « all »), tags en lecture seule.
- Messages dans l'ordre du noyau ; replié sur une ligne (auteur, date, début) sauf `expanded`. Entrée ou `o` (selon le catalogue) déplie / replie le message sous le curseur du lecteur ; `ctrl-j` / `ctrl-k` passent d'un message à l'autre.
- Corps : `segments` du noyau ; un segment `hidden` s'affiche comme une ligne atténuée « … quoted text (12 lines) », dépliée par l'action de l'app qui le fait (`docs/thread-display.md`). `only_quotes` et `no_text` donnent les mêmes mentions que l'app.
- **Corps non téléchargé** (`body_text` à `None`) : « Downloading… », remplacé à l'événement `MessageChanged`.
- **Mail sans partie texte** : la TUI affiche ce que le noyau donne dans `body_text`. Si le noyau ne tire pas de texte du HTML pour `body_text`, la phase 1 l'ajoute au noyau (`mail_html::to_text`, la fonction de l'envoi), pas à la TUI. À vérifier au début de la phase 1.
- **Retour à la ligne** au mot, à la largeur du lecteur ; les liens sont affichés en clair et, si le terminal les accepte, en hyperliens OSC 8.
- **Suspect** : `auth_suspect` ou `auth_result = "fail"` affiche une ligne d'avertissement en rouge sous l'en-tête, avec le texte de l'app.
- **HTML** : l'action de l'app qui bascule vers le HTML (`h`, `vh`) ouvre, en local, le HTML assaini dans le navigateur par défaut (fichier temporaire privé, `0600`, dans un dossier `0700`, effacé à la sortie de la TUI). Par SSH, la barre dit « HTML view is only available on this Mac ». Les images distantes restent bloquées : l'adresse `nm-remote://` n'est pas résolue.
- Défilement : `ctrl-f` / `space`, `ctrl-b`, comme l'app.
- **Pièces jointes** : une ligne par fichier sous le message (nom, taille). Une action ouvre le sélecteur des pièces jointes du mail ; Entrée **ouvre** (local : `get_attachment` puis `open`), une seconde action **enregistre** dans `~/Downloads` (sans écraser : suffixe ` (2)`), la barre donne le chemin. Par SSH : ouvrir est remplacé par enregistrer.

### 7.4 Menus, sélecteurs, questions

- Menus `;` (dossiers et dossiers virtuels, avec non lus), `@` (comptes, « all » en tête), `m` (cibles proposées du dossier courant, données par le noyau), `v` (affichage) : boîte en surimpression, ancrée sur la barre de statut, contexte `menu_navigation`. Une lettre choisit la ligne ; Échap ferme.
- Sélecteurs (`@`, `f`, `/`) : ligne de saisie en haut de la boîte, liste filtrée dessous (contexte `picker`, puis `line_edit`).
- Questions (`choice`) : une ligne dans la barre de statut avec les réponses et leurs lettres (`y` / `n`), par exemple la confirmation d'un expéditeur suspect.

## 8. Fonctions

### 8.1 Comptes et dossiers

`list_accounts` et `list_folders` au démarrage, puis à `AccountChanged` et `FolderChanged`. Avec plusieurs comptes, ouverture sur « all », Inbox. Changer de vue garde le rôle du dossier, sinon l'Inbox (`docs/geek-ui.md`). Un seul compte : pas de bloc compte, `@` sans effet.

### 8.2 Traitement

- `m` puis la cible, `d` (archiver hors Quarantine) et les autres touches directes du catalogue : `move_thread` pour un mail, `move_threads` pour les marques.
- **Quarantine** : les cibles sont des touches directes (`i n p x b d`), `m` n'ouvre rien, `u` `U` `t` `g` `r` `s` sont refusées avec le message de l'app (`ui.md`, « Quarantine »). Un mail de Quarantine n'est jamais marqué lu par la règle de la seconde.
- **Suspect** : `CONFIRMATION_REQUIRED` ouvre la question ; `y` renvoie l'appel avec `confirm_suspect`. Pour `move_threads`, les conversations laissées de côté sont dites dans la question.
- **Annulation** : chaque déplacement rend un jeton ; la TUI garde une pile de jetons de la session ; `z` appelle `undo` avec le dernier et le retire. La barre dit ce qui est défait.
- **Marques** : l'action `list.mark` (et `list.mark_all`, `alt-a` après traduction) ; Échap démarque. La barre dit le nombre.
- **Lu, drapeau** : `u` / `U` (`set_thread_seen`), `I` (`set_thread_flagged`), sur les marques ou le mail sous le curseur.
- **Règle de la seconde** (`ui.md`, « Lecture ») : un minuteur d'une seconde, armé quand l'utilisateur sélectionne un mail et désarmé s'il le quitte avant ; un mail sélectionné par l'app n'est marqué qu'en le quittant après au moins une seconde. Dans une liste filtrée, le mail qui ne correspond plus reste sous le curseur jusqu'à ce qu'on le quitte.
- Message de la barre après un déplacement : « “Devis toiture” moved to Archive », sujet coupé à 50 caractères ; plusieurs : « 3 threads moved to Archive ».

### 8.3 Recherche et filtres

- `/` ouvre la ligne de recherche ; Entrée appelle `search` ; la liste montre les résultats, la barre dit la requête ; Échap revient au dossier.
- `f` ouvre le sélecteur d'attributs de l'app (`ui.md`, « Sélecteur d'attributs ») avec les mêmes attributs, mots avec ponctuation et négation ; ce qui est envoyé au noyau est ce qu'envoie l'app (vérifier les paramètres de `list_threads` / `search` utilisés par l'app en phase 4, et ne rien recalculer côté TUI).

### 8.4 Mise à jour en direct

- `subscribe` après `hello`. `ThreadChanged` dont un `folder_id` est listé, `FolderChanged`, `MessageChanged` de la conversation ouverte : rechargement de la partie concernée.
- **Regroupement** : les événements reçus dans une fenêtre de 50 ms sont fusionnés en un seul rechargement par liste ou conversation, pour qu'une synchronisation de 10 000 mails ne fasse pas 10 000 appels.
- Rechargement de la liste : toutes les lignes déjà chargées sont redemandées (pages de 200, l'API étant à curseur, « la page autour de la sélection » n'est pas demandable), puis remplacent la liste d'un coup ; le mail sélectionné garde sa place s'il est encore là, sinon le successeur (7.2). Un rechargement en cours n'est pas relancé par de nouveaux événements : il est refait à sa fin.
- `ResyncRequired` ou trou dans les numéros : tout recharger (comptes, dossiers, liste, conversation ouverte).
- `SyncProgress` : la progression de la synchronisation dans la barre, comme l'app (« Importing Inbox: 12,300 of 44,829 », puis « Downloading mails: 41,429 left ») ; une activité sans nouvelle depuis 30 s est terminée. `ImportProgress` (import mbox) : « Importing <fichier>: N mails ».
- Rechargement : seuls les événements qui concernent la liste affichée (un `folder_id` listé, une conversation de la liste) ou la conversation ouverte rechargent quelque chose ; `FolderChanged` recharge les compteurs des dossiers. Une recherche en cours est relancée, pas remplacée par la liste du dossier. Une reconnexion avec rejeu (`replayed`) ne recharge que ce qui était en vol.
- `AccountError` : le message dans la barre, une fois.

### 8.5 Réponse

**Ouverture.** `r` `R` `F` `c` appellent `prepare_draft` (sans rien écrire, `reponse.md`, section 5). Un brouillon existant de la même réponse est rouvert (`open_draft`). L'écran de réponse **remplace le lecteur** (en `v1`, tout l'écran) :

```
From     Alice <alice@example.org> · perso                 alt-f
To       Bob Martin <bob@example.com>, carol@example.org
Cc       dave@example.net
Subject  Re: Devis toiture
After    Archive                                          alt-shift-enter
─────────────────────────────────────────────────────────────────
> Le 25 nov. 2026, Bob a écrit :
> ...                                    (body: e to edit in $EDITOR)
─────────────────────────────────────────────────────────────────
alt-enter send · e edit body · tab next field · esc keep · alt-esc discard
```

- La ligne des commandes rappelle toujours les touches en vigueur (après traduction et `keymap.toml`).
- **Champs** : De (sélecteur des adresses d'envoi, `alt-f`, `reponse.md` section 4 ter), À, Cc, Cci (affichée si elle a des adresses ou par `alt-b`), Objet, Corps. Tab / shift-Tab passent d'un champ à l'autre. Les lignes d'adresse suivent `reponse.md` (« Édition des destinataires et de l'objet ») : `enter`, `,` et `;` font une adresse du texte (`parse_addresses`), ⌫ dans une ligne vide reprend la dernière adresse sélectionnée, suggestions `suggest_recipients` dès la première lettre (8 au plus, `down` / `up`, `enter`), une adresse n'est qu'à un endroit.
- **Corps** : `e` (ou Entrée sur le champ Corps) ouvre l'éditeur. À l'ouverture d'une réponse, l'éditeur s'ouvre **aussitôt** sur le corps proposé : on écrit d'abord, on vérifie les en-têtes ensuite. Pour un nouveau mail (`c`), l'écran s'ouvre sur À.
- **Éditeur** : `$VISUAL`, sinon `$EDITOR`, sinon `vi` ; la commande est découpée comme un shell le ferait (`shell-words`), pour accepter `code --wait` ou `hx`. La TUI rend le terminal (sortie de l'écran alternatif, mode normal), lance l'éditeur sur un fichier d'un dossier privé `tui-drafts/` (`0700`, fichier `0600`) du **dossier de données** (un brouillon appartient à une base ; décidé à la revue, au lieu de « à côté de `tui-state.json` »), attend sa fin, reprend le terminal et redessine. Le fichier porte l'id du brouillon, ou, avant que le brouillon existe, ce à quoi il répond (`reply_all-1234.txt`, `forward-1234.txt`, `new.txt` pour un nouveau mail) : un texte retrouvé ne revient que dans son brouillon ou la même réponse. Pendant l'éditeur, la TUI cesse de lire le terminal (sinon crossterm prendrait les premières frappes).
- **Enregistrement** : à la sortie de l'éditeur, si le texte diffère de celui que le noyau a, `create_draft` (première fois) ou `update_draft` avec la révision connue ; sinon rien, et le fichier est effacé. Un en-tête est enregistré quand on quitte son champ. Écart assumé avec l'app : pas d'enregistrement à chaque pause de frappe, puisque la frappe a lieu dans un autre programme. Le fichier n'est effacé qu'après la réponse positive du noyau (ou l'abandon du brouillon), jamais par Échap.
- **Lignes** : l'Objet et les lignes d'adresse ont un curseur et les actions de `line_edit` ; les majuscules et les accents sont tapés tels quels ; un collage (collage « bracketed » du terminal) arrive d'un bloc, et dans une ligne d'adresse il est aussitôt lu par `parse_addresses`.
- **Rien n'est perdu** : si la TUI ou le noyau tombe pendant l'édition, le fichier reste. À la réouverture de ce brouillon (ou au démarrage, pour un fichier orphelin), un fichier plus récent que le brouillon est proposé : « Unsaved text from <date> found: y restore · n discard ». Une révision refusée (le brouillon a changé ailleurs, `brouillons.md` section 8) garde le fichier et le dit ; la TUI ne l'écrase pas.
- **Brouillon mis en forme** (`body_format = html`, écrit dans l'app) : ouvert en lecture seule, la barre dit « Formatted draft: edit it in the app ». Les en-têtes restent modifiables, l'envoi possible.
- **Envoi** : `alt-enter` (`compose.send`) fait d'abord une adresse du texte encore tapé, puis `send_draft` avec la dernière révision et le corps ; `alt-shift-enter` ouvre le choix du rangement (`reponse.md`, section 8) puis envoie. Jusqu'à la réponse du noyau, les touches de l'écran attendent (« Sending… ») : Échap fermerait un brouillon en partance. Retour au mail ; la barre dit « Sending in 5 s · z to cancel » ; `z` appelle `cancel_send` et rouvre l'écran. Un refus (`CANNOT_SEND`, pas de destinataire) laisse l'écran ouvert avec la raison. `r` sur un mail dont la réponse est dans son délai (`state = "sending"`) ne la rouvre pas : la barre le dit, `z` l'annule (comme l'app).
- **Échap** : `close_draft`, retour au mail. **Abandon** : `alt-esc` (`discard_draft`) ; `z` le restaure pendant la session (texte gardé en mémoire, `prepare_draft` avec `body`). Une proposition quittée sans rien écrire ne laisse rien : « Nothing written: no draft kept ».
- Dans Drafts, Entrée ou `r` rouvre le brouillon.

## 9. Local ou SSH

`SSH_CONNECTION` ou `SSH_TTY` présents : session distante.

| Action | Local | SSH |
| --- | --- | --- |
| Ouvrir une pièce jointe | `open <chemin>` | remplacée par l'enregistrement |
| Enregistrer une pièce jointe | `~/Downloads` | `~/Downloads` du Mac, chemin affiché |
| Voir le HTML | navigateur par défaut | refusé, avec message |
| Copier (adresse, texte d'un mail) | `pbcopy` | OSC 52 (presse-papiers du terminal client), si le terminal l'accepte |
| Éditeur | `$VISUAL` / `$EDITOR` | idem (l'éditeur tourne sur le Mac, dans la session) |

## 10. Robustesse

- **Noyau injoignable au démarrage** : message plein écran avec la commande à lancer ; nouvel essai chaque seconde ; `q` quitte.
- **Perte de la connexion** en cours de route : bannière en haut « Core unreachable · retrying », l'écran reste affiché en lecture seule ; à la reconnexion, `subscribe` avec `since`, puis rechargement si besoin. Une commande tapée pendant la coupure est refusée avec un message, jamais mise en file en silence.
- **Maintenance** (`MAINTENANCE`) : « Updating NiceMailer… », nouvel essai chaque seconde (`mise-a-jour.md`).
- **Réponses lentes** : un appel qui dépasse 300 ms affiche un indicateur discret dans la barre ; aucun ne bloque la saisie. Délai maximum par appel : 30 s, puis erreur dans la barre.
- **Erreurs** : tout `RpcError` devient un message de la barre, avec sa raison (`nm_api::reason`), jamais une sortie.
- **Logs** : `--log <fichier>` écrit un journal (`tracing`) ; rien n'est écrit sur la sortie d'erreur tant que l'écran est en mode plein écran.

## 11. Tests

Exigence : chaque fonction de la TUI est testée deux fois, dans la même modification (équivalent de « Testing the app » de CLAUDE.md).

1. **Tests unitaires** (`cargo test -p nm-tui`, inclus dans `make test`) :
   - `update` en fonction pure : une suite de `Input` (touches, réponses du `FakeCore`, événements), puis vérification de `State` et des `Effect` produits (méthode et paramètres exacts) ;
   - fonctions pures isolées : traduction des touches (`keys::to_terminal`, collisions, paires ambiguës), successeur, règle de la seconde, pagination, regroupement des événements, découpe des largeurs ;
   - **rendu** : `ratatui::backend::TestBackend` à plusieurs tailles (60×15, 80×24, 200×50), comparé à des instantanés texte (`insta`), en une et trois lignes, `v1` `v2` `v3`, Quarantine, réponse, menus, aide ;
   - `nm-client` : contre un faux serveur sur un socket temporaire (réponses désordonnées, événements intercalés, coupure, maintenance, ligne trop longue).
2. **Scénarios scriptés** (`make tui-test`, `scripts/tui-test.sh`) : fichiers `crates/nm-tui/tests/scenarios/*.tuiscript`, joués par `nicemailer-tui --script <fichier> --data-dir <dossier>` contre un **vrai noyau** lancé sur une base temporaire remplie par `nicemailer seed`. Le mode script dessine dans un `TestBackend` (aucun terminal réel, aucune frappe envoyée à une fenêtre de l'utilisateur), joue les touches, attend les états (`wait list.count >= 10`), vérifie l'état (`expect selected.subject = "…"`) et enregistre des instantanés de l'écran (`snapshot quarantine-targets`) à regarder quand la modification est visuelle. Même esprit que `apps/NiceMailer/UITests/*.uiscript` ; l'état exposé est documenté dans `docs/testing.md`.
3. **Mesure** : un test `#[ignore]` (lancé par `make bench`) vérifie l'objectif de la section 2 sur 100 000 conversations.

Le dossier temporaire de chaque scénario est un dossier neuf créé par le script (`mktemp -d` dans `/tmp`), jamais effacé à partir d'une variable (règle du dépôt) : il n'est pas effacé du tout, macOS vide `/tmp` ; chaque exécution écrit ses résultats dans un dossier neuf (`target/tui-test/run-…`, et `latest`). Le mode script n'écrit jamais `tui-state.json` et retire `VISUAL` de l'environnement (l'éditeur factice seul s'ouvre).

## 12. Documentation

Dans la même modification que le code, à chaque phase :

- `docs/tui.md` (nouveau, anglais) : lancement, options, disposition, touches et leur traduction, réglage Option de macOS par terminal, SSH, éditeur, limites de la v1 ;
- `docs/README.md` : lien vers `docs/tui.md` ; `README.md` : une ligne ;
- `docs/contract.md` : toute méthode ajoutée au noyau pour la TUI ; la section « What each client may call » si les droits changent ;
- `docs/testing.md` : `make tui-test` et le format `.tuiscript` ;
- `docs/app-bundle.md` : le binaire `nicemailer-tui` dans le bundle (phase 6) ;
- `CHANGELOG.md`, sous `## Unreleased` : une ligne par phase visible pour l'utilisateur ;
- `architecture.md` : la ligne d'état de la section 6 (« Restent … la TUI ») à la dernière phase ;
- commentaires de code selon CLAUDE.md (« Rust note: » pour tokio, `select!`, traits, `Drop`, etc.).

## 13. Plan de travail

Chaque phase est une branche fusionnable : code, tests unitaires et scénarios, documentation, CHANGELOG. `make test` et `make tui-test` passent avant de dire qu'une phase marche.

### Phase 0 : vérifications préalables (courte, sans code livré)

- Le noyau donne-t-il un `body_text` pour un mail sans partie texte ? Sinon, l'ajouter au noyau en phase 1.
- Quels paramètres l'app envoie pour le sélecteur d'attributs (`list_threads`, `search`) ? Ils doivent être disponibles tels quels.
- Comment crossterm rend `ctrl-j` en mode brut sans améliorations (Entrée ou `ctrl-j`) ?
- Quelles touches du catalogue (`raccourcis.md`, 6.1) entrent en collision après traduction : produire la liste, à mettre dans `docs/tui.md`.
- Consigner les résultats en tête de la PR de la phase 1.

### Phase 1 : `nm-client` et squelette de la TUI

- Crate `nm-client` (section 5.2), sans le CLI.
- Crate `nm-tui`, binaire `nicemailer-tui` : options `--data-dir`, `--start-core`, `--keys`, `--log`, `--script` ; `make tui` (construit avec `nm-signing/dev-unverified`, comme `make core`).
- Terminal (5.4), boucle Elm (5.3), `FakeCore`, barre de statut, liste de l'Inbox du premier compte (une ligne, pagination), lecteur (segments, repli), `j` `k`, `v1` `v2`, quitter, taille minimale, mise à jour en direct (8.4), robustesse (10).
- Mode script et `make tui-test` avec un premier scénario (ouvrir, descendre, lire).
- CHANGELOG : « A terminal interface, `nicemailer-tui`, lists and reads your mail. »

### Phase 2 : navigation et clavier

- `keymap_get`, traduction (6.2), paires ambiguës (6.3), aide `?`, `--keys`.
- Comptes et « all » (`@`), menu `;` et dossiers virtuels, `v3`, `v l`, `v s`, `tui-state.json`, `q` et `alt-q` pour quitter (`app.quit`, ajoutée au catalogue de `raccourcis.md` et à `docs/keymap.md`).
- Mail ouvert en plein écran en `v1`, sélection initiale, défilement du lecteur, HTML dans le navigateur (local).

### Phase 3 : traitement

- Menu `m`, touches directes, Quarantine (touches, refus, icônes, jamais lu), confirmation d'un suspect, marques et actions groupées, `z`, `u` `U` `I`, règle de la seconde, successeur, messages de la barre.

### Phase 4 : recherche, filtres, pièces jointes

- `/`, sélecteur d'attributs `f`, pièces jointes (ouvrir, enregistrer), local et SSH (section 9), copie OSC 52.

### Phase 5 : réponse

- Écran de réponse (8.5), éditeur externe, fichiers de brouillon privés et reprise, suggestions, De et compte d'envoi, envoi, envoi puis rangement, annulation de l'envoi, Échap / abandon / restauration, Drafts.
- Scénarios : répondre et envoyer (vers un serveur de test, `make imap-up`), abandonner puis restaurer, reprise d'un fichier orphelin (éditeur factice : `EDITOR` pointe sur un script de test qui écrit un texte connu).

### Phase 6 : bundle et installation

- `scripts/make-bundle.sh` : `nicemailer-tui` dans `Contents/Helpers/`, signé `eu.nicemailer.tui` ; `scripts/check-signature.sh` le vérifie.
- Le noyau accepte la signature de la TUI (déjà prévu : vérifier par un test du bundle).
- Le lien dans `/usr/local/bin` (bouton des Préférences, `architecture.md` section 7) reste hors de cette phase s'il n'existe pas encore pour le CLI ; sinon, l'ajouter au même endroit.

### Phase 7 : le CLI passe par `nm-client`

- `nm_client::blocking`, retrait de `Client` de `nm-cli/src/main.rs`, mêmes sorties et mêmes codes de retour ; les tests de `contract_doc.rs` suivent (`CLI_SOURCES`).

## 14. Questions ouvertes

- **`mark_viewed`** : à ajouter au contrat pour l'app et la TUI ensemble, hors de cette fonction.
- **Pièces jointes à l'envoi**, **brouillons mis en forme**, **IA**, **tags et groupes** : candidats d'une v2.
- **Localisation** : quand le CLI le sera, la TUI suivra par le même mécanisme.
