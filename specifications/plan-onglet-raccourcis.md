# NiceMailer : plan de réalisation de l'onglet Réglages > Raccourcis

Statut : réalisé (2026-12-09), étapes 1 à 8 sur la branche `keymap-settings`. Met en œuvre `raccourcis.md`, section 12 (révision du 2026-12-09, commit `5166a04`).

## 1. Périmètre

Tout ce que décrit la section 12 : l'onglet, sa capture des touches, ses avis de conflit, ses sections de menus, la recherche, Rétablir, la méthode `keymap_set`, les commandes `nicemailer keymap add|remove|reset`, les tests et la documentation.

Hors périmètre : ce que la section 12.1 laisse au fichier (menus de l'utilisateur, touche dans un contexte enfant, ordre des touches) et les touches de `;` et `m` (onglet Dossiers, inchangé).

## 2. Ce qui existe déjà

| Élément | Où | Usage pour l'onglet |
| --- | --- | --- |
| Lecture, fusion, validation de `keymap.toml` | `nm-engine/src/keymap/mod.rs` (`parse`, `merge`, `merge_menu`) | Validation finale de chaque écriture |
| Notation des touches (`Chord::parse`, `canonical`) | `keymap/notation.rs` | Touches reçues de l'app ou de la CLI |
| Catalogue (actions, portée, contextes de saisie, menus fournis) | `keymap/catalog.rs` | Tables autorisées, refus |
| Valeurs par défaut | `keymap/defaults.toml`, `defaults()` | Tables de chaque ligne de l'onglet, Rétablir |
| Écriture ligne à ligne de `[menu.goto]` | `folder_settings.rs` : `Lines` (`section`, `remove`, `set`, `ensure`), `apply_keymap` | À extraire et réutiliser (étape 1) |
| Écriture atomique sous verrou, relecture avant écriture | `config_write::update`, `update_pair` | Écriture de `keymap_set` |
| Handler du démon qui écrit puis recharge | `nm-daemon/src/main.rs`, `folders_set`, `reload_keymap` | Modèle de `keymap_set` |
| Raisons d'erreur localisées | `nm_api::reason`, `CoreReason.swift` | Refus affichés sous une ligne |
| Keymap résolue côté app, ordre des touches (celles de l'utilisateur d'abord) | `Keymap.swift` (`keys`, `label`, `menu`, `menuKey`), `Keymap.defaults` (JSON embarqué) | Pastilles, état « modifié » |
| Épellation d'un `NSEvent` | `KeyChord.of(_:)` | Capture |
| Moniteur des touches de la fenêtre principale | `InterfaceViews.swift`, `KeyRouting.route` (laisse passer les événements des autres fenêtres) | La capture installe le sien dans les Réglages |
| Onglet Dossiers : modèle, vérification à la saisie, champ de touche | `Preferences/FoldersPane.swift`, `FoldersSettingsTests.swift` | Modèle de structure et de tests |
| Libellés : seulement les actions des menus et de l'aide | `KeyAction.label` ; les actions des panneaux renvoient leur nom | À compléter (étape 4) |
| Scénarios UI avec une keymap propre | `UITests/fixtures/<scénario>.keymap.toml`, cœur réel | Scénario de l'étape 7 |

## 3. Étapes

Chaque étape est un commit (ou une petite série), testée et verte avant la suivante. Les étapes 1 à 3 ne touchent pas l'app ; les étapes 4 et 5 n'ajoutent rien de visible.

### Étape 1 — Extraire l'écriture ligne à ligne (refactoring)

- Déplacer `Lines`, `key_value`, `key_repr` de `folder_settings.rs` vers un module commun (`nm-engine/src/toml_lines.rs`), avec ses tests. `folder_settings::apply_keymap` l'utilise sans changement de comportement.
- Ajouter ce qui manque pour la keymap : retrouver la ligne commentée d'une touche dans n'importe quelle table (aujourd'hui, `set` cherche le commentaire d'une action de `[menu.goto]`), et créer une table absente à sa place dans l'ordre des valeurs par défaut (`ensure` la met à la fin).
- Tests : ceux de `folder_settings/tests.rs` passent inchangés ; tests du module pour les deux ajouts.

### Étape 2 — Noyau : `keymap::edit`

Nouveau fichier `nm-engine/src/keymap/edit.rs` :

- `rows()` : pour chaque action, les tables où elle a des touches par défaut (section 12.1). C'est la règle « une ligne par table » qui décide où `add` et `reset` sont permis.
- `apply(text, &[Change]) -> Result<Applied, EditError>` avec `Change` = `Add {table, action, key}`, `Remove {table, action, key}`, `SetMenuKey {menu, action, key}`, `Reset {table, action}`. Les changements sont appliqués dans l'ordre, sur le texte, puis le résultat est validé par `parse` : un résultat invalide est refusé en entier.
- Contrôles **avant** d'écrire, pour une raison précise et traduisible : touche réservée ; caractère ou touche de l'éditeur dans un contexte de saisie (5.2) ; table hors des lignes de l'action ; menu autre que `save` ou `view` ; touche que l'action a déjà ; fichier refusé avant le changement. `EditError` est une énumération, une variante par raison. `parse` reste le dernier garde-fou.
- Règles d'écriture (12.9) : `Add` écrit `k = "action"` (à la place de `# k = …` si elle existe) ; `Remove` supprime la ligne de l'utilisateur ou écrit `k = "none"` sur une touche par défaut ; une ligne qui redevient la valeur par défaut redevient sa ligne commentée ; `SetMenuKey` suit la sémantique « une ligne par action » des menus ; `Reset` suit 12.8.
- `Applied { text, displaced, undo }`. `displaced` vient de la comparaison de la keymap résolue avant et après : une touche qu'une autre action avait dans la même table, ou qu'un menu donnait à une autre rangée. Les avis « parent masqué », « enfant garde la touche » et « Quarantaine » se déduisent dans l'app, depuis la keymap obtenue : ils ne changent rien au fichier.
- `undo` : le texte d'avant et l'empreinte (SHA-256) du texte écrit ; `Change::Restore { text, expected }` réécrit le texte si l'empreinte du fichier est `expected`, et le refuse sinon (`raccourcis.md`, 12.9).
- Tests (`keymap/tests.rs` ou `keymap/edit_tests.rs`), au caractère près, sur trois textes de départ (vide, gabarit commenté, fichier écrit à la main avec commentaires) : chaque `Change`, chaque refus (fichier intact), Rétablir qui reprend une touche, remplacement (`Remove` + `Add`), touches déplacées, annulation.

### Étape 3 — Contrat, démon, CLI

- `nm-api` : `method::KEYMAP_SET` ; `KeymapSetParams { changes: Vec<KeymapChange> }` (énumération étiquetée par `op`) ; `KeymapSetResult { keymap: KeymapView, displaced: Vec<DisplacedKey>, undo: … }` ; raisons `KEYMAP_NOT_WRITTEN`, `KEY_RESERVED`, `KEY_TYPES_CHARACTER`, `KEY_EDITOR_NEEDS`, `KEY_ALREADY_BOUND`, `KEYMAP_TABLE_NOT_EDITABLE`, `KEYMAP_MENU_NOT_EDITABLE`, avec la touche, la table et l'action en paramètres.
- `nm-daemon` : handler `keymap_set` calqué sur `folders_set` (`spawn_blocking`, `config_write::update` sous `WRITE_LOCK`, `reload_keymap`, d'où `KeymapChanged`). Test `tests/keymap_rpc.rs` : appel, événement, fichier refusé, refus sans écriture.
- `nm-cli` : `keymap add <table> <action> <touche>`, `keymap remove …`, `keymap reset <table> <action>`, par `nm_api::method::KEYMAP_SET` (jamais une chaîne). Ils affichent les touches perdues ; status 1 et la raison en cas de refus. Contrairement à `keymap check` et `show`, ces commandes passent par le cœur, pour le verrou d'écriture et le rechargement.
- `docs/contract.md` (méthode et commandes ; les tests de `contract_doc.rs` le vérifient).
- `CoreReason.swift` + `Localizable.xcstrings` : textes en anglais et en français des nouvelles raisons.

### Étape 4 — App : libellés, noms des contextes, sections

- `KeyAction.label` pour toutes les actions (une soixantaine manquent : `line_edit`, `picker`, `menu_navigation`, `choice`, `ai_panel`, `compose`, `contact_filter`, une partie de `screen`). Libellés en minuscules comme dans l'aide ; les rangées des menus `s` et `v` gardent leur majuscule.
- Noms en clair des 16 contextes (12.2), traduits.
- `ShortcutSections` (fonctions pures, nouveau fichier `Preferences/ShortcutSections.swift`) : le tableau des sections de 12.2 ; `rows(keymap:)` construit les lignes (action, table, pastilles dans l'ordre, touche par défaut ou non, marque 12.6, ligne orange sans touche) et les rangées de menu avec leur suite complète ; `notices(before:after:displaced:)` produit les avis de 12.4 ; `filter(query:)`, `filter(key:)`, `modifiedOnly`.
- Tests unitaires : chaque action du catalogue (via `keymap-defaults.json`) dans exactement une section ou une section de menu ; lignes par table de `menu.save`, `menu.view`, `picker.attributes` ; libellé ≠ nom, en anglais et en français ; ordre des pastilles ; marques 12.6 ; chaque type d'avis ; recherche par libellé, nom, contexte, `cmd-shift-t` et `⇧⌘T`.

### Étape 5 — App : capture d'une touche

- `KeyCapture` : un moniteur local `keyDown` installé seulement pendant une capture et retiré ensuite. Il renvoie `nil` (l'événement ne va ni au menu de l'app ni aux champs), sauf pour ⌘Q (rendu à AppKit) et Échap (qui abandonne). Une pression sur un modificateur seul n'est pas un `keyDown` : rien à faire. Abandon aussi quand la fenêtre perd le focus.
- Le moniteur de la fenêtre principale laisse déjà passer les événements des autres fenêtres (`KeyRouting.isForMainWindow`) : aucune interférence, mais un test le fixe.
- Tests unitaires : la touche épelée (avec les cas de `KeyChord` déjà testés), Échap, ⌘Q, modificateurs.

### Étape 6 — App : l'onglet

- `PreferencesTab.shortcuts`, `Preferences/ShortcutsPane.swift` (vue) et `ShortcutsModel` (`@Observable`, `@MainActor`) : chargé depuis `AppModel.keymap`, rechargé à `KeymapChanged` ; chaque action appelle `keymap_set` puis garde le dernier avis et son annulation ; erreur sous la ligne jusqu'au changement suivant ; mode lecture seule quand `keymap.error` ; avertissements en orange.
- Vue : champ de recherche (⌘F) avec bouton « chercher une touche », interrupteur « Modifiés seulement », liste en sections, pastilles (+, ×, clic pour remplacer), Rétablir, ligne d'avis avec Annuler, sections de menus avec suite complète, lien « Modifier dans Dossiers » (`preferencesTab = .folders`), « Ouvrir keymap.toml » et « Afficher dans le Finder ».
- `.uiTarget(...)` sur chaque élément cliquable ; `Runner.state()` expose les lignes visibles (libellé, table, touches), l'avis, l'erreur de ligne, le mode lecture seule.
- `InterfaceController` / `FakeCore` : `keymap_set` dans `FakeCore`, qui enregistre l'appel et rend une réponse préparée (la logique est dans le cœur, testée à l'étape 2).
- Tests unitaires du modèle avec `FakeCore` : chaque geste produit le bon `keymap_set` ; avis et Annuler ; erreur ; lecture seule.

### Étape 7 — Scénario UI

`UITests/keymap-settings.uiscript`, avec `fixtures/keymap-settings.keymap.toml` (une ligne écrite à la main, `I = "goto.inbox"` dans `[mail]`, pour 12.6) et le cœur réel : tous les cas de 12.10, dont un retour dans la fenêtre principale pour vérifier que `e` archive et que l'aide l'affiche. Second scénario court (ou cas dans le premier) : fichier refusé, onglet grisé. Regarder les instantanés.

### Étape 8 — Documentation et notes de version

- `docs/keymap.md` : retirer « There is no screen to edit it » ; nouvelle section « Settings > Shortcuts » ; commandes `add|remove|reset` ; « For developers » (module `edit.rs`, sections de l'app, test de couverture des sections).
- `docs/contract.md` (fait à l'étape 3, relu ici).
- `CHANGELOG.md`, `## Unreleased` : une ligne pour l'onglet, une pour les commandes CLI.
- `raccourcis.md` et `ui.md` : statut de la section 12 → implémentée, avec la date.

`make test` et `make ui-test` verts avant de dire que c'est fait.

## 4. Risques

| Risque | Parade |
| --- | --- |
| Les refus du cœur sont aujourd'hui des messages anglais avec une ligne, pas des raisons traduisibles | Contrôles explicites dans `edit.rs` avec une raison par cas (étape 2) ; `parse` en dernier garde-fou, son message affiché tel quel dans le cas restant |
| Écriture d'une touche dans une table qui n'existe que commentée, ou d'une touche quotée (`"?"`, `"cmd-+"`) | Tests au caractère près sur le gabarit, avec des touches à quoter |
| `menu.save` : une ligne sur deux est une variante `_open` affichée à droite dans le menu ; un `SetMenuKey` sur l'une peut prendre la touche de l'autre | Cas de test dédiés ; l'avis le dit comme tout déplacement |
| Ajouter une touche la met en premier (fusion, `mod.rs` l.404) : l'aide affiche alors la nouvelle | Voulu (section 7) ; l'infobulle de la première pastille le dit |
| Les sections de l'onglet et les groupes de l'aide (`Help.swift`) sont deux listes | L'aide reste choisie à la main (lignes combinées « suivant / précédent ») ; le test de couverture empêche qu'une action manque dans l'onglet |
| Onglet Dossiers et onglet Raccourcis écrivent le même fichier | Même verrou d'écriture, relecture avant écriture ; chaque onglet suit `KeymapChanged` |
| Taille de `Localizable.xcstrings` (environ 80 entrées nouvelles) | Une étape à part (4), relue seule |

## 5. Décisions prises

1. **Annuler** (2026-12-09) : texte d'avant et empreinte, par une opération `restore` réservée à l'annulation, plutôt que des changements inverses, qui ne redonnaient pas le texte exact. `raccourcis.md`, 12.4 et 12.9, corrigés en conséquence.
2. **Branche** : le travail se fait dans le worktree `keymap-settings`, fusionné à la fin.
