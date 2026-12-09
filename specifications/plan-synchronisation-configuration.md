# NiceMailer : plan de réalisation de la synchronisation de la configuration

Statut : proposé (2026-12-05). Met en œuvre `synchronisation-configuration.md` (révision du 2026-12-05).

## 1. Périmètre

Tout ce que décrit `synchronisation-configuration.md` :

- dossier `nicemailer-sync`, messages update et stock, format version 1 ;
- fusion « la plus récente l'emporte », avec la priorité de l'utilisateur sur le noyau et le rejet des dates futures ;
- publication des modifications locales (file, regroupement, spool), lecture périodique, compaction ;
- auteurs : nom par Mac, alerte, refus, annulation, historique ;
- ajout d'un compte dont la boîte est déjà synchronisée, activation, désactivation ;
- titres de conversation ;
- contrat, CLI, app, documentation.

Hors périmètre : tout ce que la spec écarte (section 1, « Ce qui reste hors périmètre »).

## 2. Décisions déjà prises

Toutes celles de la spec et de `revue-synchronisation-configuration.md`, « Suite donnée ». Ce plan n'en ajoute pas ; les choix qu'il laisse ouverts sont à la section 7.

## 3. Analyse de l'existant

Ce qui existe déjà et sert de base :

| Élément | Où | État |
| --- | --- | --- |
| Rôle de dossier `config`, exclu des listes et des passes | `schema.sql`, `queries.rs:173`, `sync.rs:838` | Fait |
| `folder.date_role_modified`, `address.date_auth_policy_modified`, `date_sender_kind_modified`, `tag.date_deleted`, `contact_group.sync_key`, `date_deleted`, `contact_group_member.date_removed` | `schema.sql` (version 24) | Colonnes présentes ; à vérifier qu'elles sont toutes renseignées par les commandes |
| Action de spool sans message | `initial_archive` (`nm-engine/src/sync/spool.rs:356`) | Modèle à suivre pour `push_config` |
| `kind = 'push_config'` dans `pending_action` | `schema.sql` | Prévu, jamais créé |
| Client IMAP : `STATUS`, `CREATE`, `APPEND` (avec `APPENDUID`), `UID FETCH` (dont `INTERNALDATE`), `UID STORE`, `UID EXPUNGE`, `UID MOVE` | `nm-proto/src/imap/session.rs` | Fait ; vérifier `BODY.PEEK[HEADER.FIELDS (…)]` dans `FetchItems` |
| Réglages `[config_sync]` (`push_delay_secs` = 5) et clé de compte `config_sync` | `nm-engine/src/config.rs` | À aligner sur la spec |
| Points d'écriture des éléments synchronisés | `screening.rs` (`set_address_screening`, `set_domain_screening`, `record_auth_policy`, `undo`), `senders.rs` (`set_sender_kind`), `setup.rs` (`set_folder_roles`), `library.rs` (tags, groupes, membres), `thread_title.rs` (`set_title`) | Chacun devra alimenter la file de publication |
| Décisions automatiques datées par `unixepoch()` | `reception.rs:390`, `import.rs:638`, `setup.rs:134` | À passer à la date `0` |
| Journal, filtre par source, écran Historique | `library.rs:457` (`list_history_groups`), `HistoryDisplay.swift` | Ajouter `author` |
| Index pour le filtre « vue dans la boîte » | `idx_message_from (from_address_id, folder_id)`, `idx_message_address_address` | Suffisent pour un test par entrée (une recherche indexée, puis le compte par `folder`) |
| Index pour retrouver une conversation par `Message-ID` | `idx_message_msgid (account_id, message_id_hdr)`, `idx_message_reference_ref` | Faits |

## 4. Stratégie de test

Les mêmes trois niveaux que `plan-imap.md`, section 4 :

1. **Tests unitaires sans réseau** : format, fusion, validation, filtre, file de publication, application d'entrées reçues, recherche de conversation. La fusion est testée par propriétés : commutativité, associativité, idempotence, sur des ensembles d'entrées générés (dépendance de test `proptest` à ajouter, sinon toutes les permutations de petits ensembles).
2. **Tests d'intégration contre Dovecot** (`make imap-test`), configurations complète et minimale (sans UIDPLUS, sans CONDSTORE) : **deux noyaux sur la même boîte**, chacun avec sa base, comme les tests de déplacements concurrents de la phase 5 de `plan-imap.md`.
3. **Pannes injectées** (mandataire TCP) : coupure pendant l'`APPEND`, entre l'`APPEND` et l'`EXPUNGE` de la compaction, pendant le téléchargement d'un stock.

Critère de convergence : une commande `nicemailer config-sync verify <compte>` compare l'état fusionné du serveur et la base locale (entrées filtrées) ; les tests d'intégration l'exécutent après chaque scénario, sur les deux noyaux.

App : chaque écran a son test unitaire (Swift Testing, `FakeCore`) et son scénario `.uiscript`, selon `CLAUDE.md`.

## 5. Phases

Chaque phase se termine par `make test` vert, sa documentation et, si l'utilisateur peut la remarquer, une ligne dans `CHANGELOG.md`. Les phases 1 à 3 ne touchent pas au réseau et peuvent être livrées sans que la synchronisation soit active.

### Phase 1 : préalables dans le code existant

But : que les données locales soient justes **avant** qu'on les publie.

- **Décisions du noyau à la date `0`** : `reception.rs`, `import.rs`, `setup.rs`. Migration : remettre à `0` la date des décisions dont la dernière ligne `screening` d'`audit_log` vient de `core`. Vérifier que l'affichage d'une date de décision (historique, panneau expéditeur) ne montre jamais « 1970 ».
- **Dates locales `max(maintenant, date_existante + 1)`** : une seule fonction SQL ou Rust, utilisée par toutes les écritures d'un élément synchronisé (screening, `auth_policy`, provenance forcée, rôle, tag, groupe, membre, titre).
- **Titres** : colonnes `thread.custom_subject_key` et `date_custom_subject_modified` ; `set_title` les renseigne (clé choisie au premier titre, jamais recalculée) ; à la fusion de deux conversations, le titre le plus récent l'emporte (remplace la règle actuelle de `thread_title.rs`) ; `docs/thread-titles.md` mis à jour.
- **Pierres tombales** : vérifier que chaque suppression pose sa date (`tag.date_deleted`, groupes, membres, retrait de décision, retrait de titre) et qu'une recréation suit la spec (`groupes.md`, `modele de donnees.md`).
- **Normalisation des clés** : adresses et domaines en minuscules, domaines en Unicode NFC ; vérifier ce que fait l'ingestion aujourd'hui et corriger si besoin, avec migration des doublons.
- **Réglages** : `ConfigSyncSettings` (`poll_interval_secs` 120, `push_delay_secs` 60, `push_max_delay_secs` 300, `compact_max_updates` 200, `compact_max_age_days` 14) ; clé de compte `config_sync_author` (obligatoire si `config_sync`, une ligne, sans caractère de contrôle, 64 caractères au plus) ; gabarit de `config.toml` et `docs/configuration.md`.

Tests : une décision du noyau ne remplace jamais une décision existante et porte la date `0` ; la migration ; dates locales strictement croissantes même après une date en avance ; titre : clé stable, fusion de deux conversations titrées ; validation des nouvelles clés.

Réalisé (5 décembre 2026, branche `config-sync-1`) :

- Schéma version 25 (`to_25`) : `thread.custom_subject_key` et `date_custom_subject_modified`, remplis pour les conversations déjà titrées (clé : premier mail qui a un `Message-ID` ; date : dernière ligne `rename_thread`, sinon maintenant) ; décisions automatiques et rôles proposés remis à `0` d'après la dernière ligne d'`audit_log` de chaque adresse ou dossier.
- Décisions automatiques à `0` : `reception.rs` (destinataires d'un mail envoyé, raison `sent_to`), `import.rs` et `setup.rs` (raison `sent_correspondent`) ; rôle proposé à la découverte d'un dossier (`sync.rs`). Écart avec la spec d'origine : la raison `sent_to` a la source `imap` ou celle du client qui a envoyé, pas `core` ; c'est donc la date `0` qui désigne une décision automatique (spec, section 5, corrigée).
- `max(maintenant, date_existante + 1)` écrit en SQL dans chaque requête concernée : décision d'adresse et de domaine, `auth_policy`, provenance forcée, rôle, tags (`date_modified`), groupes, membres, titre. Annuler une première décision rend NULL ; annuler une décision datée la redate.
- Titres : `set_title` choisit la clé une fois et date chaque changement, retrait compris ; à la fusion de deux conversations, le titre le plus récent l'emporte (`insert.rs`), avec sa clé.
- Normalisation des clés : rien à changer en base (adresses déjà en minuscules) ; la conversion des domaines internationalisés se fera à l'entrée et à la sortie du format (phase 2).
- Pierres tombales : vérifiées pour les tags, groupes, membres et décisions ; le titre retiré garde sa date.
- Réglages : `[config_sync]` complet (`poll_interval_secs` 120, `push_delay_secs` 60, `push_max_delay_secs` 300, `compact_max_updates` 200, `compact_max_age_days` 14), clé de compte `config_sync_author` (obligatoire si `config_sync`, une ligne, 64 caractères au plus).
- Tests : `tests/migrations.rs` (version 25), `tests/screening.rs`, `tests/setup.rs`, `tests/reception.rs`, `tests/library.rs`, `tests/thread_title.rs`, `nm-engine/tests/config.rs` ; scénario `mailbox.uiscript` à la version 25.

### Phase 2 : format et fusion (code pur)

But : tout ce qui ne dépend ni de la base ni du réseau. Crate `nm-sync`, sans base ni réseau.

- Types du document (serde) : sections connues, **champs et sections inconnus conservés** (`serde_json::Value` à côté des champs typés).
- Objet du message : lecture et écriture de `<horodatage>_<type>_<auteur>` (auteur = tout après le deuxième `_`, RFC 2047 pour le non-ASCII).
- Construction et lecture du message MIME : en-tête `X-NiceMailer-Config: 1`, texte d'explication (anglais et français), pièce jointe JSON.
- Fusion : par attribut (adresses, domaines), en bloc (autres sections) ; départage par JSON canonique puis auteur ; une fonction `merge(a, b)`.
- Validation d'une entrée : énumérations, adresse, domaine (dont domaines publics, `domaines-publics.md`), tag, couleur, titre (`nm_api::thread_title`), dates futures par rapport à l'`INTERNALDATE`.
- Limites : 100 entrées et 64 Ko par update, 8 Mo par stock ; découpage d'une liste d'entrées en updates.

Tests : propriétés de la fusion ; aller-retour du format ; champs inconnus conservés ; objets d'auteur avec `_`, accents, espaces ; chaque règle de validation ; limites et découpage.

**Réalisé** (branche `config-sync-2`) :

- Crate `nm-sync` : `canonical` (JSON canonique), `document` (sections, entrées, auteurs), `merge`, `normalize` (minuscules, punycode décodé, NFC), `check` (format, puis règles du Mac), `split`, `subject`, `message` (MIME).
- La fusion travaille sur le JSON lui-même (`serde_json::Value`) : les champs et sections inconnus sont conservés sans code particulier.
- La liste des domaines publics passe de `nm-store` à `nm-core` (`public_domains.rs`), avec le test des sous-domaines ; `nm-store` la réexporte.
- `nm-core::compose::unstructured` devient public : l'objet RFC 2047 des messages de synchronisation l'utilise.
- La limite du nom d'auteur de `config.rs` vient de `nm-sync`.
- Tests : 23 tests unitaires, et 5 propriétés `proptest` sur 2 000 cas chacune (commutativité, associativité, idempotence, ordre quelconque de plusieurs messages, découpage puis fusion).
- Précisions reportées dans la spec : forme imposée aux sections futures, départage complet (source, puis entrée entière), contrôles message par message avant la fusion, deux niveaux de contrôle, expéditeur `.invalid`.

### Phase 3 : côté base

But : la base sait produire ce qu'il faut publier et appliquer ce qu'elle reçoit. Toujours sans réseau.

- **Migration** (version suivante) : `audit_log.author`, tables `config_sync_outbox`, `config_sync_state`, `config_sync_pending`, `sync_author` ; `schema.sql` et ses commentaires.
- **File de publication** : chaque point d'écriture de la section 3 inscrit l'entrée, dans sa transaction, pour chaque compte synchronisé dont elle passe le filtre (section 6 de la spec). Jamais pour la source `core`, ni pour une modification reçue (`config_sync`).
- **Filtre de confidentialité** : adresse vue (expéditeur ou destinataire d'un message du compte) ; domaine (adresse du domaine ou d'un sous-domaine) ; groupe (un membre, actuel ou retiré, vu) ; mesurer sur la grande boîte de référence (`make bench`).
- **Lecture de la file** : valeurs actuelles de la base, au format de la phase 2 ; retrait des entrées envoyées non modifiées depuis.
- **Application d'entrées reçues**, en une transaction : auteur refusé ignoré, `by = 'core'` ignoré, fusion avec la valeur locale, création d'une adresse ou d'un domaine inconnu, rôle différé si le dossier manque, `modified_by = 'config_sync'` avec la date reçue, ligne `audit_log` avec `author` et la source distante dans `detail`, auteur nouveau enregistré, événements (`AccountChanged`, conversations et dossiers annoncés).
- **Titres** : recherche de la conversation par `Message-ID` puis `References`, sinon `config_sync_pending` ; application à l'insertion d'un message (`insert.rs`) par une recherche indexée.
- **Auteurs** : refuser, accepter (vide `applied` pour forcer une relecture complète), « Annuler ses décisions » à partir d'`audit_log`, entrée par entrée, si l'entrée n'a pas été modifiée depuis.
- **Activation** : liste des entrées locales de l'utilisateur, filtrées, pour le premier stock.

Tests : chaque point d'écriture alimente la file (et pas pour `core`) ; filtre ; application (plus récent, plus ancien, égalité, pierre tombale, adresse inconnue, rôle différé) ; aucune écriture déclenchée par une application ; titre en attente puis appliqué ; refus, acceptation, annulation ; journal avec auteur.

**Réalisé** (branche `config-sync-3`) :

- Schéma version 26 : `thread.custom_subject_by`, `audit_log.author`, l'index partiel `idx_thread_custom_subject_key`, les quatre tables et les triggers `config_sync_*`. La migration reprend le texte des triggers dans `schema.sql`, pour n'en avoir qu'une copie.
- La file est remplie par des **triggers** plutôt qu'à chaque point d'écriture : toutes les écritures posent déjà `modified_by` (ou `custom_subject_by`) dans la même requête que leur date. Une ligne de `config_sync_state` marque un compte synchronisé.
- `nm-store/src/config_sync.rs` : activation (file remplie avec les choix passés de l'utilisateur), désactivation, lecture de la file au format de `nm-sync`, retrait après envoi, application (avec journal et auteur), entrées en attente (titres, rôles, membres), auteurs (liste, refus, acceptation, annulation).
- Écart avec le plan : les titres en attente ne sont pas appliqués à l'insertion d'un message, mais réessayés après chaque synchronisation des mails et chaque lecture du dossier (`apply_config_sync_pending`). L'insertion reste sans coût supplémentaire.
- Mesure sur 100 000 conversations (`seed`, release) : environ 1,4 ms par décision avec ou sans synchronisation (le trigger ne se voit pas), décision de domaine < 1 ms, lecture de la file < 1 ms (test `the_triggers_stay_cheap_on_a_big_mailbox`, ignoré par défaut).
- Tests : 17 tests (`crates/nm-store/tests/config_sync.rs`).

### Phase 4 : moteur IMAP

But : lire, écrire et compacter contre un vrai serveur. Dans `nm-engine/src/sync/`, un module `config_sync.rs`.

- **Dossier** : repéré par la liste des dossiers (préfixe et séparateur de l'espace de noms personnel) ; rôle `config` ; disparition constatée = arrêt pour ce compte, sans recréation, problème dans `config_sync_state`.
- **Lecture** toutes les `config_sync.poll_interval_secs`, sur la connexion de travail, en dehors des passes : `STATUS` ; si changement, `UID FETCH 1:* (UID INTERNALDATE BODY.PEEK[HEADER.FIELDS (SUBJECT X-NICEMAILER-CONFIG)])` ; téléchargement des UID non appliqués ; contrôles ; application (phase 3) ; `UIDVALIDITY` changé = relecture complète.
- **Écriture** : action `push_config` sans message, une seule en attente par compte (comme `initial_archive`) ; minuteries de regroupement (60 s de calme, 300 s au plus) ; envoi à l'arrêt du noyau (borné dans le temps, pour ne pas retarder l'arrêt) ; `APPEND` `\Seen` ; contrôle de l'`INTERNALDATE` par `APPENDUID` (sans UIDPLUS : `UID SEARCH` sur l'objet) ; horloge en avance = suppression du message, entrées gardées, problème signalé, nouvel essai.
- **Compaction** : déclenchement (200 updates ou 14 jours), délai aléatoire, relecture, fusion, `APPEND` du stock, suppression des seuls UID lus et des messages rejetés pour date future ; sans UIDPLUS, `EXPUNGE` simple ; sur Gmail, déplacement dans `[Gmail]/Trash` ; jamais si un message a un format plus récent.
- **Format plus récent** : sections connues appliquées, updates permis, compaction interdite, problème signalé.
- **Activation** : création du dossier, lecture, compaction avec les entrées locales.
- Commande de diagnostic `nicemailer config-sync verify <compte>`.

Tests contre Dovecot, deux noyaux sur la même boîte : décision propagée ; pierre tombale ; écritures simultanées ; deux compactions simultanées (deux stocks, puis un) ; update déposé pendant une compaction conservé ; noyau resté arrêté pendant une compaction qui retrouve tout dans le stock ; horloge en avance simulée (fausse horloge du noyau) ; message illisible ignoré et jamais supprimé ; format plus récent ; `UIDVALIDITY` changé ; dossier supprimé ; configuration minimale sans UIDPLUS ni CONDSTORE. Pannes injectées : coupure pendant l'`APPEND` et entre l'`APPEND` et l'`EXPUNGE`.

**Réalisé** (branche `config-sync-4`) :

- `nm-engine/src/sync/config_sync.rs` : lecture (`STATUS`, liste des en-têtes, téléchargement des seuls UID non appliqués, contrôles message par message, application en une transaction), envoi, compaction, activation (création du dossier, lecture, premier stock avec les choix locaux), désactivation au démarrage du worker, envoi à l'arrêt (5 s au plus ; le démon attend ses workers `STOP_WAIT` = 6 s au lieu de 2). Le dossier reçoit le rôle `config` en base.
- Branchement dans la boucle de la connexion de travail : après chaque passe, et sur un réveil propre (`until_due`) qui ne lance pas de passe des mails. `sync_now` force la lecture et l'envoi.
- **Écart 1** : pas d'action de spool `push_config`. La file de publication est déjà la file d'attente persistante ; l'envoi en part directement (spec mise à jour, section 7).
- **Écart 2** : la commande `nicemailer config-sync verify` est reportée à la phase 6, avec les autres méthodes du contrat. Les tests vérifient l'état directement en base.
- Problèmes signalés dans `config_sync_state.problem` : `folder_gone`, `clock_ahead`, `format_newer`, `stock_too_big` ; un `AccountChanged` à chaque changement.
- Tests (`crates/nm-daemon/tests/config_sync_rpc.rs`, 9 tests, ajoutés à `make imap-test`) : décision, titre et pierre tombale dans les deux sens, sur les deux serveurs ; compaction et Mac arrivé plus tard ; envoi à l'arrêt ; horloge en avance (fausse horloge `NICEMAILER_TEST_CLOCK_AHEAD`) ; dossier supprimé ; messages étrangers, illisibles et de format plus récent conservés ; deux stocks lus ensemble puis remplacés par un ; `UIDVALIDITY` changé.
- **Non couvert** : un serveur sans UIDPLUS (les deux serveurs de test l'annoncent) et la corbeille de Gmail ; les coupures réseau injectées pendant l'`APPEND` et entre l'`APPEND` et l'`EXPUNGE`. Le cas « coupure entre l'`APPEND` du stock et l'`EXPUNGE` » laisse deux stocks et les anciens updates, état couvert par le test des deux stocks.
- Question 3 : la proposition (5 s) est appliquée, en attendant une décision.

### Phase 5 : ajout d'un compte, activation, désactivation

But : le parcours de la section 7 de la spec, « Ajout d'un compte ».

- `test_account` : repère `nicemailer-sync`, lit stock et updates sans rien écrire, renvoie les auteurs et les rôles reçus.
- `add_account` : nouvel ordre. La configuration lue est appliquée en premier, puis viennent les dossiers manquants, les rôles, les décisions des correspondants, l'archivage initial et le premier screening. Écrit `config_sync = true` et `config_sync_author`.
- Activation et désactivation d'un compte existant : par `set_config` sur la clé du compte ; l'activation lance la séquence de la spec au rechargement.
- Valeur par défaut du nom d'auteur : nom court de l'utilisateur macOS, fourni par l'app (le noyau n'a pas à le deviner).

Tests (Dovecot) : nouveau noyau sur une boîte déjà synchronisée : rôles repris, aucun dossier du workflow en double, aucun expéditeur décidé en Quarantine, aucune décision `inbox` automatique qui l'emporte ; activation sur une boîte neuve : premier écrit = stock ; désactivation.

**Réalisé** (branche `config-sync-5`) :

- `test_account` lit le dossier sans rien écrire (`nm_engine::sync::config_sync::read_folder`, même contrôle message par message que le worker) et renvoie `shared` (auteurs, nombre d'entrées, format plus récent). Les rôles reçus passent avant les propositions dans `roles`.
- `add_account` relit le dossier, choisit les dossiers d'après les rôles reçus, puis en base : compte, rôles, **configuration reçue appliquée**, correspondants, archivage. La lecture est enregistrée (`config_sync_state`) : le worker ne relit pas les mêmes messages et n'écrit pas de premier stock. Paramètres `config_sync` et `config_sync_author` ; résultat `config_sync` et `shared_applied`.
- **Écart 1** : l'activation et la désactivation passent par `update_account` (`config_sync`, `config_sync_author`), et non par `set_config` : `accounts.toml` est écrit par les méthodes des comptes, `config.toml` par `set_config`. Désactiver garde `config_sync_author` dans le fichier.
- **Écart 2** : un rôle laissé tel que l'écran le montrait (rôle reçu ou proposition) est un choix du noyau, daté 0 et non publié ; seul un rôle changé par l'utilisateur est daté et publié. L'app envoie tous les rôles, changés ou non : sans cette règle, chaque nouveau Mac republiait tous ses rôles et l'emportait sur ceux des autres. Les rôles d'un compte ajouté sans synchronisation sont donc aussi datés 0, comme ceux découverts au fil de l'eau (phase 1).
- **Écart 3** : le CLI reçoit dès maintenant `account add --share --author` et `account set --share/--no-share --author` : sans eux, `account add` était refusé sur une boîte partagée. Nom par défaut : `$USER`. `list_accounts` donne `config_sync` et `config_sync_author`.
- Raisons de refus : `config_sync_author_missing`, `config_sync_author_invalid`, `config_sync_read_only`.
- Tests : `config_write` (écriture des deux clés, arrêt qui garde le nom) ; Dovecot (`config_sync_rpc.rs`) : nouveau Mac sur une boîte partagée (auteurs et rôle reçus dans `test_account`, refus sans nom, décisions reçues qui l'emportent sur l'acceptation des correspondants, mail d'un expéditeur décidé jamais en Quarantine, pas de dossier Todo en double, rôle reçu avec son auteur, aucun envoi propre, décision suivante reçue par l'autre Mac) ; activation depuis les réglages (premier écrit = stock, reçu par un autre Mac) puis désactivation (plus rien dans la file ni sur le serveur, dossier conservé).

### Phase 6 : contrat et CLI

- Méthodes (noms à confirmer à l'écriture) : `config_sync_status(account)` (état, problème, auteurs, entrées en attente), `list_sync_authors(account)`, `set_sync_author_refused(account, name, refused)`, `revert_sync_author(account, name)`, `push_config_now(account)` ; paramètre `authors` de `list_history` et `list_history_groups`.
- Événements : nouvel auteur, problème de synchronisation (format, horloge, dossier disparu).
- Droits : rien pour l'agent MCP au-delà de la lecture de l'état ; refus et annulation réservés à l'app et au CLI.
- CLI : `nicemailer config-sync status | authors | refuse | accept | revert | push | verify`.
- `docs/contract.md` et `crates/nm-cli/src/contract_doc.rs`.

Tests : chaque méthode dans `nm-daemon/tests` ; droits ; documentation du contrat à jour (tests existants).

**Réalisé** (branche `config-sync-6`) :

- Méthodes `config_sync_status`, `set_sync_author_refused`, `revert_sync_author`, `config_sync_verify` ; paramètre `authors` de `list_history` et `list_history_groups`, champ `author` de leurs lignes et lots (deux auteurs font deux lots). Trois raisons d'erreur : `config_sync_off`, `config_sync_not_read`, `sync_author_unknown`.
- Événements séquencés `ConfigSyncChanged` (problème, auteur refusé ou accepté, nouvel auteur) et `ConfigSyncNewAuthor` ; ils remplacent l'`AccountChanged` émis en phase 4, la liste des comptes ne montrant ni l'un ni l'autre.
- CLI `nicemailer config-sync status | refuse | accept | revert | push | verify`.
- `config_sync_verify` : lecture du dossier sur une connexion à elle, en lecture seule, vérifiée et fusionnée comme à la réception, puis comparaison dans les deux sens ; chaque écart a sa raison (`outbox`, `refused`, `pending` expliqués ; `not_sent`, `not_applied` non). Les choix de ce Mac sont listés en remplissant la file d'envoi comme une activation, dans une transaction annulée ensuite.
- Tests : base (comparaison, filtre de l'historique), droits, et deux tests contre Dovecot (cycle complet d'un auteur : annonce, refus, annulation, acceptation, vérification ; compte qui ne partage pas).

Écarts avec le plan :

1. **Pas de `list_sync_authors` ni de commande `authors`** : les auteurs sont dans `config_sync_status`, que l'app lira de toute façon pour l'état ; `config-sync status` les affiche.
2. **Pas de `push_config_now`** : `config-sync push` appelle `sync_now`, qui lit le dossier et envoie la file sans attendre, avec une passe des mails. Une méthode de plus pour éviter cette passe ne valait pas la peine.
3. **Rien pour l'agent MCP**, pas même l'état : aucun outil n'en a l'usage, et la liste blanche reste fermée par défaut.
4. **Accepter de nouveau un auteur** relit le dossier tout de suite (`Syncer::config_sync_now`), sans passe des mails.

Limite connue, antérieure à cette phase : l'activation, et donc la vérification, ne retient un choix sur une adresse que si `modified_by` de la ligne n'est pas `config_sync`. Une adresse dont un attribut a été reçu après qu'un autre a été choisi ici n'est donc pas dans le premier stock. Rare (il faut une réactivation) ; la corriger demanderait une source par attribut.

### Phase 7 : app

- **Ajout d'un compte**, écran « Sur le serveur » : interrupteur de synchronisation, nom d'auteur prérempli, boîte déjà synchronisée (interrupteur verrouillé, auteurs listés, rôles reçus préremplis).
- **Réglages du compte** : état, problème (format, horloge, dossier disparu), auteurs avec Refuser, Accepter et « Annuler ses décisions ».
- **Alerte** pour un nouvel auteur.
- **Historique** : filtre « Synchronisation » puis par auteur ; colonne auteur.
- **Panneau `ctrl-r`** : mention « visible par les autres utilisateurs de la boîte » quand le compte est synchronisé avec d'autres auteurs.
- Toutes les chaînes dans le String Catalog, en anglais et en français.

Tests : unitaires contre `FakeCore` (états, actions) et un scénario `.uiscript` par écran ; `make test` et `make ui-test` ; captures examinées.

**Réalisé** (branche `config-sync-7`) :

- Ajout d'un compte : bloc « Partagé avec d'autres Mac » juste sous « Sur le serveur », interrupteur désactivé par défaut, nom prérempli (`NSUserName()`, un nom fixe dans les scénarios pour ne pas y mettre celui du Mac) ; boîte déjà partagée : interrupteur allumé et verrouillé, auteurs cités ; « Seulement regarder » ne partage jamais. Nom vide ou invalide refusé sur son champ, avant tout appel.
- Page du compte (`AccountSharing`) : interrupteur et nom (`update_account`), état (problème d'abord, puis modifications en attente, puis « à jour »), autres Mac avec Refuser / Accepter et « Annuler ses modifications… », confirmé dans la page plutôt que dans un dialogue.
- Alerte : `ConfigSyncNewAuthor` affiché dans la barre d'état (ton d'accent), un clic ouvre la page du compte ; la page vue efface l'alerte.
- Historique : colonne « qui » au nom de l'auteur ; `f` puis `o` (autres Mac), puis un chiffre par auteur.
- `ctrl-r` : titre du panneau « Titre privé, vu par les autres utilisateurs de cette boîte » quand un autre Mac partage le compte.
- 33 chaînes, dans les 18 langues du catalogue (et non seulement anglais et français), sans pluriel (formulation « … : %lld »).
- Tests : `ConfigSyncTests` (20 tests), filtre de l'Historique et panneau `ctrl-r` ; scénario `config-sync.uiscript`.

Écarts :

- Le scénario ne couvre ni le filtre par auteur nommé de l'Historique ni la mention de `ctrl-r` : dans un scénario, la fenêtre principale parle au vrai cœur, qui n'a aucun compte partagé. Les tests unitaires les couvrent.
- L'alerte d'un nouvel auteur disparaît quand la page du compte est vue, pas seulement au clic sur l'alerte.

### Phase 8 : documentation, essai réel, publication

- `docs/config-sync.md` (nouveau) : fonctionnement, limites, Gmail, diagnostic ; mises à jour de `docs/configuration.md`, `docs/thread-titles.md`, `docs/contract.md`.
- `CHANGELOG.md`, `## Unreleased` : une ligne par changement visible (synchronisation, nom d'auteur, historique par auteur, titres partagés).
- **Essai réel**, deux Mac sur une boîte de test : un serveur Dovecot ou un hébergeur classique, puis Gmail (mot de passe d'application) pour vérifier qu'aucune copie ne s'accumule dans All Mail.
- Mise à jour de `plan-imap.md` (ligne « Synchronisation de la configuration entre Mac » du périmètre).

**Réalisé en partie** (branche `config-sync-8`) : la documentation.

- `docs/config-sync.md`, écrit au fil des phases, complété : un résumé en tête, et les sections « Gmail », « Limits », « Diagnosing ».
- Pages voisines : `thread-titles.md` (section « Shared between Macs » ; la phrase « pas encore réalisée » retirée), `screening.md` et `folder-workflow.md` (les décisions venues d'un autre Mac, les décisions du noyau datées 0), `core-library.md` (`author` et `authors` de l'historique), `spool.md` (ce qui ne passe pas par le spool), `README.md` (le crate `nm-sync`), l'index `docs/README.md`, et le périmètre de `plan-imap.md`.
- `docs/configuration.md`, `docs/contract.md`, `docs/accounts.md`, `docs/geek-ui.md` et `CHANGELOG.md` l'avaient été avec leurs phases.

Reste à faire : l'**essai réel** sur deux Mac, sur un serveur classique puis sur Gmail. Tant qu'il n'est pas fait, la documentation dit que Gmail n'a pas été essayé.

## 6. Ordre et dépendances

```
Phase 1 ──► Phase 2 ──► Phase 3 ──► Phase 4 ──► Phase 5 ──► Phase 8
                                      │
                                      └──► Phase 6 ──► Phase 7
```

- Les phases 1 et 2 peuvent avancer en parallèle : la phase 2 ne lit pas la base.
- Les phases 1 à 3 sont livrables seules : elles corrigent des données locales et préparent la synchronisation sans rien envoyer.
- La synchronisation reste inactive pour l'utilisateur (`config_sync` sans effet, comme aujourd'hui) jusqu'à la fin de la phase 5. Les phases 6 et 7 la rendent visible.
- Une branche par phase, fusionnée dans `master` quand sa phase est terminée.

## 7. Questions ouvertes

1. ~~`proptest`~~ : retenu, comme dépendance de test (2026-12-05).
2. ~~Emplacement du code de format et de fusion~~ : crate à part, `nm-sync` (2026-12-05).
3. ~~Envoi à l'arrêt du noyau~~ : 5 s au plus (2026-12-06).
4. ~~Nom de la commande CLI~~ : `nicemailer config-sync` (2026-12-06).
