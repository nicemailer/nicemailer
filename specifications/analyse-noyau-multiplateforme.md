# NiceMailer : évolution du noyau pour l'iPhone, le Mac Intel et un serveur Debian

Statut : analyse, décembre 2026. Ce document suit `analyse-multiplateforme.md` et traite le premier des deux chantiers, le noyau. L'interface viendra ensuite.

## 1. Objectifs et hypothèses

| Cible                  | Contenu                                                                                                              | Rôle                                                                                                            |
| ---------------------- | -------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| **iPhone**             | App SwiftUI, noyau intégré à l'app                                                                                   | Compagnon : lire, ranger, décider des expéditeurs de la Quarantine, répondre ; pas de serveur ; synchro au retour au premier plan |
| **Mac Intel, app**     | App complète, macOS 14, **bundle `x86_64` séparé** (pas d'app universelle, pour ne pas alourdir l'app Apple Silicon) | Usage normal                                                                                                    |
| **Mac Intel, serveur** | Noyau et CLI sans interface, **avec le Keychain**, pour des Mac anciens                                              | Screening et exécution des décisions en permanence, sur une machine dédiée                                      |
| **Debian, serveur de screening** | Noyau en profil `screening` et CLI, sans interface graphique ni trousseau, **sans les bruts ni les corps** : en-têtes et métadonnées de tous les mails | Screening et exécution des décisions en permanence, sur une machine dédiée et modeste (section 7.6) |
| **Debian, serveur complet** | Noyau en profil `full`, CLI (puis TUI), sans interface graphique ni trousseau, **avec toute la base** : SQLite et mails bruts | Client mail complet utilisé par SSH ; screening et exécution des décisions en permanence (section 7.7) |

Hypothèses retenues :

- **Noyaux indépendants.** Chaque machine a son noyau et sa base. Elles se coordonnent par la boîte IMAP : les déplacements et le dossier `nicemailer-sync` (`synchronisation-configuration.md`), comme deux Mac aujourd'hui.
- **SSH suffit pour le CLI.** Sur une machine dédiée, on utilise le CLI par SSH ; l'architecture le permet déjà.
- **Interface locale sur un noyau distant : plus tard.** Le CLI ou l'app d'un poste pilotant le noyau d'un autre est intéressant mais pas prioritaire ; il pose des questions de sécurité à traiter à part (section 9.6).
- **OAuth2 et mot de passe** : les deux types de comptes doivent pouvoir être suivis par un serveur.

**Vocabulaire**, aligné sur `dossiers.md` :

- le **screening** est l'application des décisions à un mail reçu : un expéditeur décidé va dans le dossier de sa décision, un expéditeur sans décision va en Quarantine (« frontière du screening », action `screen` de `audit_log`) ;
- une **décision de screening** est le choix de l'utilisateur sur une adresse ou un domaine (Inbox, Newsletter, Paperwork, Banned). Elle est **toujours manuelle** : le noyau ne décide jamais à la place de l'utilisateur ;
- l'**exécution sur le stock** est le rangement des mails déjà reçus selon une nouvelle décision ;
- un **noyau complet** connaît tous les mails de la boîte, au moins leurs en-têtes : celui du Mac, du serveur complet et du serveur de screening. L'iPhone, qui n'en connaît qu'une fenêtre, est un **noyau partiel** ;
- le **serveur complet** et le **serveur de screening** sont les deux profils d'un serveur sans interface graphique, utilisé par le CLI (et la TUI pour le serveur complet).

Les trois opérations sont détaillées en section 9.

## 2. Synthèse

Le noyau est déjà bien découpé. **Il est presque entièrement portable**, mais deux points bloquent :

1. **La couche qui assemble les bibliothèques est un programme, pas une bibliothèque.** Les crates du noyau sont bien séparées : environ 70 000 lignes (`nm-store`, `nm-engine`, `nm-ai`, `nm-api`, `nm-proto`, `nm-core`) sont des bibliothèques réutilisables telles quelles. Mais `nm-daemon` (≈ 8 800 lignes : l'état partagé `Core`, la répartition des ~100 méthodes du contrat, les règles de parallélisme et les sessions, l'orchestration de l'IA, des brouillons et de la configuration des comptes) est déclaré comme binaire (`[[bin]]`, sans `lib.rs`). Or une crate Rust ne peut dépendre que d'une bibliothèque : l'iPhone, qui ne peut pas lancer de processus séparé, ne peut ni lancer ce binaire ni réutiliser son code. **Il faut le déplacer dans une bibliothèque `nm-host`** ; `nm-daemon` devient un adaptateur mince entre le socket et `nm-host`. Le code s'y prête déjà en partie : `answer()` et `call()` traitent une requête sans rien savoir du socket ; seules les règles d'ordre, de parallélisme et les sessions sont mêlées à `serve()` (section 4).
2. **Quelques dépendances à macOS sont codées en dur, sans couche d'abstraction** :
   - le Keychain de macOS (`nm-engine/keychain.rs`) ;
   - les horloges et le réveil du Mac (`sync/clock.rs`) ;
   - la vérification de la signature des clients (`nm-signing`, `nm-daemon/signing.rs`) ;
   - `launchctl` (`update.rs`, CLI, MCP) ;
   - les chemins `~/Library/…` (`nm-api`).

   Le reste est portable ou déjà isolé : `Secrets` est un trait, l'attribut de quarantaine a son `cfg`, TLS et SQLite sont multiplateformes.

Une fois ces deux points traités, chaque cible n'est plus qu'une combinaison de briques :

```
                  ┌──────────────────────────────────────────────┐
                  │ nm-core · nm-proto · nm-store · nm-engine    │  portables
                  │ nm-ai (routes HTTP)                          │
                  └──────────────────────┬───────────────────────┘
                                         │
                  ┌──────────────────────▼───────────────────────┐
                  │ nm-host : Core, contrat (call), connexions,  │  bibliothèque,
                  │ événements, synchro, IA, brouillons, import  │  sans transport
                  └───────┬───────────────────────────┬──────────┘
                          │                           │
        ┌─────────────────▼─────────────┐   ┌─────────▼─────────────────┐
        │ nm-daemon : socket Unix,      │   │ nm-ffi : ABI C,           │
        │ admission, limites, service   │   │ staticlib / XCFramework   │
        │ (launchd / systemd)           │   │                           │
        └──┬──────────┬──────────┬──────┘   └─────────┬─────────────────┘
           │          │          │                    │
     Mac arm64   Mac Intel   Debian               iPhone
     Mac x86_64  (serveur)   (complet ou
     (apps)                  screening)

  nm-platform : secrets, horloges, chemins, service, admission — une implémentation par OS
```

Le **serveur Debian** demande le plus de travail nouveau : secrets sans trousseau, OAuth2 sans navigateur, systemd, paquet. Il a deux profils, tous deux utilisés par le CLI. Le **serveur complet** est le noyau du Mac sans l'app, avec la TUI en plus (section 7.7). Le **serveur de screening** garde les en-têtes de tous les mails, mais ni leurs bruts ni leurs corps. Il fait le même screening avec le même code. Il demande surtout qu'un brut absent devienne un état normal du noyau, ce que l'iPhone demande aussi (section 7.6). L'**app Mac Intel** est surtout un travail de build. Le **serveur Mac Intel** réutilise presque tout, mais pose la question du Keychain sur une machine sans personne devant. L'**iPhone** dépend de `nm-host` et d'une politique de synchro partielle à spécifier.

Un troisième point touche la spec plutôt que le code : **l'iPhone peut enregistrer une décision de screening, mais pas l'exécuter sur toute la boîte**, puisqu'il n'en a qu'une fenêtre. La synchronisation de la configuration doit donc pouvoir transporter une **décision à exécuter**, que le premier noyau complet qui la reçoit exécute sur ses mails (section 9.4). Cette évolution doit être livrée dans les noyaux complets (Mac, serveurs) avant l'app iPhone.

## 3. État des lieux du noyau

### 3.1 Taille des crates (lignes de `src/`, commentaires compris)

| Crate | Lignes | Portabilité |
| --- | --- | --- |
| `nm-store` | 31 600 | Portable. Seul spécifique : l'attribut `com.apple.quarantine` des pièces jointes, déjà sous `cfg(target_os = "macos")`. Les règles de réception (`reception.rs`) y sont écrites en SQL, mêlées à l'algorithme : à extraire pour l'iPhone, dont la fenêtre ne contient pas toutes les conversations (section 9.5). |
| `nm-engine` | 17 500 | Portable sauf `keychain.rs` (`security_framework::os::macos`), `sync/clock.rs` (`CLOCK_UPTIME_RAW`, `kern.waketime`), le chemin de `config.toml`. Le `Secrets` est déjà un trait (`secrets.rs`), avec `MemorySecrets` pour les tests. |
| `nm-daemon` | 8 800 | Le cœur du noyau, **lié au socket** : `Core`, `call()`, `serve()`, `ai.rs`, `drafts.rs`, `setup.rs`, `sync.rs`, `extract.rs`, `events.rs`. Spécifiques à macOS : `signing.rs` (jeton d'audit du pair), `update.rs` (`launchctl`). |
| `nm-ai` | 7 600 | Portable. La route `claude_code` lance un processus : impossible sur iOS. |
| `nm-api` | 5 700 | Portable, sauf `paths::data_dir()` (`~/Library/Application Support/NiceMailer`). |
| `nm-proto` | 5 000 | Portable : `tokio-rustls`, `rustls-platform-verifier` (magasin de certificats du système, y compris sous Linux et iOS), `hickory-resolver`. Le DNS ne sert qu'à trouver les serveurs MX à l'ajout d'un compte et lit `/etc/resolv.conf`, absent sur iOS. CONDSTORE est déjà pris en charge. |
| `nm-cli` | 3 900 | Portable, sauf `core_agent.rs` (`launchctl`). |
| `nm-core` | 3 600 | Pur, portable. |
| `nm-mcp` | 3 200 | Spécifiques : chemins `~/Library`, `launchctl`. |
| `nm-signing` | 450 | Spécifique à macOS (`SecCode`). |

Aucun `Cargo.toml` n'a de section `[target.'cfg(...)'.dependencies]` : `security-framework` est compilé partout, ce qui empêche aujourd'hui le build Linux.

### 3.2 Un `Core` collé au socket

`nm-daemon/src/main.rs` (3 000 lignes) contient à la fois :

- **ce qui est propre au socket** : `bind`, `serve` (lecture des lignes, limites, file par client), l'admission (`signing.rs`, `limits.rs`) ;
- **ce qui est le noyau** : la structure `Core` (base en écriture, pools de lecture, moteur, OAuth2, journal d'événements, synchro, IA, maintenance), la fonction `call()` qui répartit ~100 méthodes, `session_call()`, l'import, la réindexation.

Les **règles d'une connexion** sont aussi dans `serve()` : lectures en parallèle, commandes dans l'ordre, `hello` et `subscribe` traités à la lecture (`architecture.md`, section 5). Ce sont des règles du contrat, pas du transport : l'iPhone doit les avoir aussi.

Le moteur de synchro, lui, est déjà découplé : `nm_engine::sync::SyncHost` (`write`, `read`, `event`, `transient`, `raw`) est un trait que `nm-daemon` implémente.

## 4. Chantier commun A : extraire `nm-host`

### 4.1 Ce qui part dans `nm-host`

- `Core` et sa construction (`open_store`, pools, moteur, OAuth2, synchro, IA, journal d'événements), paramétrés par une `HostConfig` (section 4.3).
- `call()`, `session_call()`, `with_store()`, `forward()`, `command()`, `workflow()`, l'import, la réindexation, le rattrapage des expéditeurs.
- `ai.rs`, `drafts.rs`, `setup.rs`, `sync.rs`, `extract.rs`, `events.rs`, et la partie de `rights.rs` qui décide des droits d'une source (pas la façon dont la source est établie).
- **Une `Connection`** sans transport, qui porte les règles de connexion d'aujourd'hui :

```rust
// Esquisse, pas une API arrêtée.
let host = Host::open(config)?;                  // démarre le noyau dans le processus
let conn = host.connect(Source::App);            // la source est établie par l'appelant
conn.request(json_line) -> impl Future<Output = String>;  // réponse JSON-RPC
conn.events() -> Receiver<String>;               // notifications, après `subscribe`
host.suspend(); host.resume();                   // cycle de vie (iOS, sommeil)
host.shutdown();
```

### 4.2 Ce qui reste dans `nm-daemon`

- Le socket Unix : `bind`, `serve`, lecture et écriture des lignes, limites de taille et de débit (`limits.rs`).
- **L'admission** : comment une connexion obtient sa `Source`. Aujourd'hui la signature (`nm-signing`) ; sous Linux, l'identité Unix du pair (section 7.4).
- Le service : maintenance et mises à jour (`update.rs`), `launchd` ou `systemd`, journal dans un fichier.

### 4.3 `HostConfig` : un noyau réglable par cible

Plusieurs constantes supposent aujourd'hui un Mac de bureau ; elles deviennent des réglages de construction du noyau :

| Réglage                                          | Mac                  | Serveur complet (`full`)                                    | Serveur de screening (`screening`)                                           | iPhone                                           |
| ------------------------------------------------ | -------------------- | ----------------------------------------------------------- | ---------------------------------------------------------------------------- | ------------------------------------------------ |
| Base des mails                                   | Complète             | Complète                                                    | En-têtes et métadonnées de tous les mails, sans bruts ni corps (section 7.6) | Fenêtre partielle                                |
| Connexions de lecture (clients + synchro)        | 6 + 3                | 2 + 3                                                       | 1 + 3                                                                        | 2 + 1                                            |
| Cache SQLite (lecture / écriture)                | 32 / 64 Mio          | 16 / 64 Mio                                                 | 8 / 32 Mio                                                                   | 8 / 16 Mio                                       |
| Synchro                                          | Miroir complet, IDLE | Miroir complet, IDLE                                        | Miroir des en-têtes, IDLE                                                    | Fenêtre partielle, au premier plan (section 8.3) |
| Surveillance des fichiers de config (`watch.rs`) | Oui                  | Oui                                                         | Oui                                                                          | Non                                              |
| IA                                               | Oui                  | Oui                                                         | Non                                                                          | Routes HTTP seulement                            |
| `Secrets`                                        | Keychain macOS       | Keychain macOS (Mac Intel) ou fichier (Debian, section 7.2) | Fichier (section 7.2)                                                        | Keychain iOS                                     |

### 4.4 Un risque déjà écarté par la spec, et pourquoi ce n'est pas le cas ici

`architecture.md` (section 6, option D) a écarté « App liée au noyau via UniFFI, socket pour les autres : deux chemins, comportements qui divergent ». La divergence venait de **deux contrats** (une API typée par FFI et le JSON-RPC du socket). Ici, il n'y a **qu'un contrat et une seule répartition** : `Connection::request` reçoit la même ligne JSON-RPC, qu'elle vienne du socket ou de Swift. Seul le transport change.

Conséquences pratiques :

- les tests du contrat se font sur `nm-host` directement, sans socket, donc plus vite ;
- les tests actuels de `nm-daemon/tests` restent, et vérifient en plus le transport ;
- sur Mac, **rien ne change** : l'app passe toujours par le socket, le noyau reste un agent unique.

Il faudra mettre à jour `architecture.md` pour dire que l'option D reste écartée sur Mac, et pourquoi l'iPhone est un cas différent.

### 4.5 Coût et méthode

C'est un **déplacement de code**, pas une réécriture : environ 7 000 des 8 800 lignes de `nm-daemon` partent dans `nm-host`. La frontière existe déjà en partie dans `main.rs` : `answer()` (qui mesure et enveloppe la réponse) et `call()` (la répartition) reçoivent une requête déjà lue et ne connaissent pas le socket ; seule `serve()` mêle le transport aux règles d'ordre, de parallélisme et aux sessions (`session_call()`), et c'est elle qu'il faut couper en deux pour obtenir `Connection`. Ordre conseillé, chaque étape laissant `make test` au vert :

1. Créer `nm-host` et y déplacer `Core` et ses modules, sans changer de comportement ; `nm-daemon` en dépend.
2. Extraire `Connection` de `serve()` : les règles d'ordre et de parallélisme passent dans `nm-host`, `serve()` ne fait plus que lire et écrire des lignes.
3. Introduire `HostConfig` et faire lire les constantes de la section 4.3.
4. Ajouter les tests de contrat sur `nm-host` en direct.

## 5. Chantier commun B : une couche de plateforme

Plutôt que des `cfg` dispersés, une crate `nm-platform` regroupe ce qui dépend du système, avec une implémentation par OS. Les autres crates n'en voient que les traits ou les fonctions.

| Domaine                                        | macOS                                                   | iOS                                                                                                    | Linux                                                                    |
| ---------------------------------------------- | ------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------ |
| Secrets                                        | Keychain de session (actuel `keychain.rs`)              | Keychain de protection des données (`kSecUseDataProtectionKeychain`, `AfterFirstUnlockThisDeviceOnly`) | Fichier, chiffré ou non (section 7.2)                                    |
| Horloge continue (temps réel, sommeil compris) | `CLOCK_MONOTONIC`                                       | `CLOCK_MONOTONIC`                                                                                      | `CLOCK_BOOTTIME`                                                         |
| Horloge éveillée (s'arrête en sommeil)         | `CLOCK_UPTIME_RAW`                                      | `CLOCK_UPTIME_RAW`                                                                                     | `CLOCK_MONOTONIC`                                                        |
| Dernier réveil                                 | `kern.waketime`                                         | à vérifier (bac à sable) ; sinon écart des deux horloges                                               | écart des deux horloges                                                  |
| Dossier de données                             | `~/Library/Application Support/NiceMailer`              | conteneur de l'app, `Library/Application Support`                                                      | `$XDG_DATA_HOME/nicemailer`, ou `/var/lib/nicemailer` en service système |
| Fichiers de configuration                      | `~/.config/nicemailer`                                  | conteneur de l'app                                                                                     | `$XDG_CONFIG_HOME/nicemailer`, ou `/etc/nicemailer`                      |
| Admission d'un client                          | Signature (`nm-signing`)                                | Sans objet (un seul client, dans le processus)                                                         | `SO_PEERCRED` (uid, gid)                                                 |
| Service                                        | `launchd` (`SMAppService` ou plist installé par le CLI) | Sans objet                                                                                             | `systemd`                                                                |
| Pièces jointes téléchargées                    | Attribut de quarantaine                                 | Rien (le bac à sable protège)                                                                          | Rien                                                                     |
| DNS (MX à l'ajout d'un compte)                 | `/etc/resolv.conf`                                      | `res_query` du système, ou DNS sur HTTPS                                                               | `/etc/resolv.conf`                                                       |

Dans les `Cargo.toml`, `security-framework` et `core-foundation` passent sous `[target.'cfg(target_vendor = "apple")'.dependencies]`, et `nm-signing` sous `cfg(target_os = "macos")`.

**À faire en premier, car peu coûteux et révélateur** : un job de CI qui lance `cargo check` sur `x86_64-unknown-linux-gnu`, `x86_64-apple-darwin` et `aarch64-apple-ios` pour `nm-core`, `nm-proto`, `nm-store`, `nm-engine` et `nm-host`. Les erreurs de compilation donneront la liste exacte de ce qui reste.

## 6. Mac Intel

### 6.1 L'app Mac Intel (macOS 14)

C'est surtout du build ; le code ne change presque pas.

- **Deux bundles construits séparément**, `aarch64-apple-darwin` et `x86_64-apple-darwin`, chacun avec son noyau, son CLI et son MCP, sans `lipo`. Swift : `swift build --arch x86_64`. `scripts/make-bundle.sh` prend l'architecture en paramètre ; `scripts/check-signature.sh` vérifie aujourd'hui la présence d'arm64 et doit vérifier l'architecture attendue.
- **Même identifiant d'app** (`eu.nicemailer.NiceMailer`) et même équipe de signature. Une base ou des mots de passe du Keychain restent donc lisibles si l'utilisateur passe d'un Mac Intel à un Mac Apple Silicon (le Keychain reconnaît le noyau par son équipe et son identifiant, pas par son architecture).
- **Deux flux Sparkle** (un appcast par architecture). C'est la solution la plus sûre : une app Intel ne doit jamais se voir proposer une mise à jour arm64. Deux DMG par release, avec la vérification de CI en double.
- **Tests** : `make test` et les scénarios d'interface doivent tourner au moins une fois par release sur une machine Intel, ou sous Rosetta, qui ne remplace pas une vraie machine pour les mesures de performance.

Il reste à vérifier que rien dans le Swift ou le Rust ne suppose arm64 (instructions SIMD, pages de 16 Kio). Je n'en ai rien vu dans le noyau.

### 6.2 Le serveur Mac Intel (sans interface, avec Keychain)

Les mêmes binaires que l'app Intel (noyau, CLI), **sans l'app**, livrés à part : `.pkg` notarisé, ou archive signée.

**Version de macOS minimale.** Rust cible macOS 10.12 au plus bas pour `x86_64-apple-darwin`. `rustls-platform-verifier` s'appuie sur l'évaluation de confiance de macOS 10.14 et plus. Je propose **macOS 11 Big Sur** au minimum : il tourne sur des Mac de 2013, et en dessous il n'y a plus ni mises à jour de sécurité ni certificats racines à jour. 10.15 est techniquement possible si un Mac précis le demande. Le minimum doit être fixé par la variable `MACOSX_DEPLOYMENT_TARGET` du build du serveur, distincte de celle de l'app (14.0).

**Démarrage sans l'app.** `SMAppService` n'existe que pour une app. Le CLI installe donc lui-même l'agent :

- `nicemailer service install` écrit `~/Library/LaunchAgents/eu.nicemailer.core.plist` (`KeepAlive`, `RunAtLoad`), pointant vers le noyau installé, puis le charge avec `launchctl bootstrap gui/<uid>` ;
- `nicemailer service uninstall`, `status`, `restart` ;
- les commandes existantes (`core stop`, `core start`) restent valables.

**Le Keychain sur une machine sans personne devant.** C'est le point délicat. Le noyau lit les mots de passe dans le trousseau de session, qui n'est déverrouillé que lorsque l'utilisateur est connecté.

| Option | Avantages | Inconvénients |
| --- | --- | --- |
| **Agent de session + ouverture de session automatique** (recommandé) | Aucun changement au noyau ; le trousseau est ouvert au démarrage ; même chemin que l'app | L'ouverture automatique exige **FileVault désactivé** : un disque volé est lisible. Sur une machine dédiée, enfermée, c'est souvent acceptable, mais ce doit être un choix explicite. |
| Agent de session, ouverture manuelle après chaque redémarrage | FileVault possible | Après une coupure de courant, plus de mise en quarantaine jusqu'à ce que quelqu'un ouvre une session (en SSH, `security unlock-keychain` suffit, mais il faut y penser). |
| `LaunchDaemon` et trousseau dédié | Démarre sans session | Il faut déverrouiller ce trousseau, donc stocker son mot de passe quelque part : on retombe sur le problème de Debian, avec plus de complexité. Écarté. |

**Accès par SSH.** Le CLI lancé en SSH parle au noyau par le socket ; il ne touche jamais le Keychain. Le CLI doit être signé de la même équipe que le noyau (`nm-signing`), ce qui est le cas des binaires livrés.

**Mises à jour.** Sparkle vit dans l'app ; `prepare_update` est réservé à l'app (`rights.rs`). Pour le serveur, il faut une commande `nicemailer update`, qui télécharge, vérifie la signature et la notarisation, met le noyau en maintenance puis le remplace. Elle doit pouvoir appeler `prepare_update` : nouvelle source `Admin`, ou droit accordé au CLI. Variante plus simple : publier les mises à jour par Homebrew (tap) et laisser `brew upgrade` faire.

**OAuth2.** Le flux actuel ouvre le navigateur du Mac qui exécute le noyau : par SSH, il n'y en a pas. Même problème et même réponse que sous Debian (section 7.3).

## 7. Serveur Debian

Le serveur Debian a **deux profils**, au choix de l'utilisateur, tous deux sans interface graphique et utilisés par le CLI :

| | Serveur de screening (section 7.6) | Serveur complet (section 7.7) |
| --- | --- | --- |
| Rôle | Screening et exécution des décisions sur le stock, en permanence | Le même travail permanent, et un client mail complet par SSH |
| Données | En-têtes et métadonnées de tous les mails dans SQLite, sans bruts ni corps : quelques centaines de Mio (à mesurer) | Toute la base : SQLite et mails bruts (`stockage-brut.md`), plusieurs Gio |
| Mise en route | Import des en-têtes seulement | Import initial complet : quelques heures pour une grosse boîte |
| Interfaces | CLI : comptes, décisions de screening, Quarantine (expéditeur, objet, verdict), état, journal | CLI et TUI : lire, chercher, ranger, répondre |
| Machine | Modeste (un Raspberry Pi suffit vraisemblablement) | Disque et mémoire à la mesure de la boîte |

Les sections 7.1 à 7.5 valent pour les deux profils. Le Mac Intel serveur (section 6.2) peut offrir le même choix, puisque le profil n'est qu'un réglage de `HostConfig` (section 4.3).

### 7.1 Forme du service

| Option | Pour qui |
| --- | --- |
| **Service système** (recommandé pour une machine dédiée) | Utilisateur système `nicemailer`, `StateDirectory=nicemailer` (`/var/lib/nicemailer`), `ConfigurationDirectory=nicemailer` (`/etc/nicemailer`), `Restart=on-failure`, durcissement systemd (`ProtectSystem=strict`, `ProtectHome=yes`, `NoNewPrivileges=yes`, `PrivateTmp=yes`, `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6`). Le CLI s'utilise avec `sudo -u nicemailer nicemailer …`, ou par appartenance au groupe `nicemailer` si le socket est en `0660`. |
| Service utilisateur (`systemctl --user`, `loginctl enable-linger`) | Une machine personnelle partagée, sans droits root ; chemins XDG. |

Livraison : un `.deb` avec le noyau, le CLI, l'unité systemd, la page de manuel, et `postinst` qui crée l'utilisateur. Cibles `x86_64` et `aarch64` (un Raspberry Pi 4 ou 5 suffit vraisemblablement). Les mises à jour passent par le paquet (`apt`, ou un `.deb` publié sur GitHub). Le mode maintenance du noyau sert toujours aux migrations de schéma.

### 7.2 Les secrets sans trousseau : avantages et inconvénients

Un point de départ honnête : sur cette machine, **la base et les mails bruts sont en clair** dans `/var/lib/nicemailer`. Chiffrer les secrets ne protège donc pas les mails déjà téléchargés. Cela protège **l'accès à la boîte** (lire les mails futurs, envoyer, supprimer), qui vaut plus qu'une copie à un instant donné. Contre un attaquant qui exécute du code sous l'utilisateur `nicemailer` ou sous root, aucune option ne protège : le noyau doit pouvoir lire les secrets pour travailler. Sur le **serveur de screening**, il n'y a ni bruts ni corps, mais la base garde les expéditeurs, les destinataires et les objets de tous les mails ; les secrets restent ce qu'il y a de plus précieux à protéger.

Contrainte propre à OAuth2 : **Microsoft peut renvoyer un nouveau jeton de renouvellement à chaque renouvellement**, que le noyau enregistre avant de s'en servir (`oauth2.md`, section 6, « Rotation »). Le stockage doit donc être **inscriptible par le noyau**, pas seulement lisible.

| Option | Avantages | Inconvénients |
| --- | --- | --- |
| **1. Fichier en clair, `0600`**, dans le dossier de l'utilisateur dédié | Simple, sans dépendance ; le noyau y écrit les jetons renouvelés ; même modèle que `mbsync` ou `fetchmail` avec mot de passe en config | Lisible par root, par tout code tournant sous cet utilisateur, et **dans les sauvegardes** et sur un disque retiré de la machine |
| **2. Fichier chiffré, clé fournie par systemd-creds** (`LoadCredentialEncrypted=`, clé liée au TPM2 s'il existe, sinon à la clé de l'hôte `/var/lib/systemd/credential.secret`) | Les secrets restent chiffrés dans les sauvegardes ; avec un TPM, un disque retiré ne les livre pas. Le noyau garde la clé en mémoire et **réécrit le fichier chiffré** à chaque renouvellement, donc OAuth2 fonctionne. | systemd 250 ou plus (Debian 12 et suivantes). Sans TPM, la clé de l'hôte est sur le même disque : seules les sauvegardes qui l'excluent sont protégées. Plus de code (chiffrement authentifié, par exemple `chacha20poly1305`). Si le TPM est réinitialisé, il faut ressaisir les mots de passe. |
| 3. Secret Service (D-Bus : gnome-keyring, KeePassXC) | Standard des bureaux Linux | Demande une session D-Bus et un trousseau déverrouillé : au démarrage d'un serveur, il faut un mot de passe, donc le même problème. **Inadapté au serveur**, à garder pour un futur client Linux de bureau. |
| 4. `password_command` (`pass`, `gopass`, Vault, CLI d'un gestionnaire de mots de passe) | Les secrets restent dans l'outil de l'utilisateur ; s'intègre à une infrastructure existante | **Lecture seule** : ne peut pas conserver les jetons OAuth2 renouvelés, ni recevoir un `set_password` du CLI. `pass` demande un agent GPG déverrouillé au démarrage. La commande vient de la configuration, qui doit être protégée en écriture. |

**Recommandation : 2, avec 1 comme repli, et 4 en option pour les mots de passe seulement.**

- Une seule implémentation du trait `Secrets` (« fichier de secrets ») : si la clé `nicemailer-secrets-key` est présente dans `$CREDENTIALS_DIRECTORY`, le fichier est chiffré ; sinon il est en clair, en `0600`, et le noyau l'écrit dans son journal et dans `status`.
- `password_command` par compte (`accounts.toml`) pour les comptes à mot de passe qui le veulent ; refusé pour un compte OAuth2, avec une erreur qui dit pourquoi.
- Le coût reste contenu : `Secrets` est déjà un trait, `MemorySecrets` montre la forme.

### 7.3 OAuth2 sans navigateur

Le flux actuel (`oauth2.md`, section 5) écoute la redirection sur la boucle locale de la machine du noyau, et le client ouvre le navigateur. Sur un serveur, le navigateur est ailleurs. Cela vaut pour Debian comme pour le Mac Intel serveur.

| Option | Avantages | Inconvénients |
| --- | --- | --- |
| **Flux « device code »** (Microsoft) | Fait pour ce cas : le CLI affiche un code et une URL, l'utilisateur se connecte depuis n'importe quel appareil | Microsoft seulement. Il faut activer les « flux clients publics » dans l'inscription Entra. Les organisations le bloquent parfois par accès conditionnel (hameçonnage par code d'appareil). `oauth2.md` l'avait mis hors périmètre : à rouvrir. |
| **Coller l'URL de redirection** | Fonctionne avec tout fournisseur qui accepte la redirection sur la boucle locale ; aucun tunnel. L'utilisateur ouvre l'URL sur son poste ; après consentement, le navigateur affiche une erreur sur `http://127.0.0.1:<port>/?code=…` ; l'utilisateur copie cette adresse dans le CLI, et le noyau vérifie `state` et échange le code avec le `code_verifier`, qui n'a pas quitté le noyau | Expérience peu naturelle, à bien expliquer dans le CLI |
| Tunnel SSH (`ssh -L <port>:127.0.0.1:<port>`) | Aucun nouveau flux | Le port est aujourd'hui tiré au hasard : il faut une option de port fixe. Technique pour l'utilisateur. |
| Faire le flux sur le Mac et transférer les jetons | Aucun flux sans navigateur à écrire | Viole le principe « les jetons ne passent jamais par un client » (`oauth2.md`, section 3). Écarté. |

**Recommandation : device code pour Microsoft, et coller l'URL de redirection comme repli universel.** Les deux passent par le CLI ; l'événement `OAuthFinished` reste le même.

**Gmail.** NiceMailer ne fait aujourd'hui OAuth2 que pour Microsoft (`oauth2.md`). Un compte Gmail se connecte par **mot de passe d'application**, ce qui marche aussi sur un serveur. OAuth2 pour Gmail est un projet à part. À ma connaissance, le scope IMAP de Google est « restreint » : il impose une vérification par Google et un audit de sécurité annuel payant. De plus, le flux device code de Google n'accepte pas ce scope.

### 7.4 Admission des clients sans signature

Sous Linux, il n'y a pas de signature de code à vérifier.

- **Socket** dans un dossier `0700` (ou `0750` avec le groupe `nicemailer`), fichier `0600` ou `0660`.
- **`SO_PEERCRED`** : le noyau refuse tout pair dont l'uid n'est ni le sien ni root, ou dont le groupe n'est pas `nicemailer`.
- **Source** : sans signature, la source déclarée dans `hello` n'est pas vérifiable. Une connexion `mcp` garde ses restrictions (liste blanche de `rights.rs`). Ce qui demande une source vérifiée (l'envoi par un agent, `mcp.md`, phase 3) reste **refusé sous Linux**, ce qui est cohérent avec la règle actuelle des builds non vérifiés.
- Un serveur n'a pas besoin de l'app, donc les méthodes qui lui sont réservées (`prepare_update`) passent par une source `Admin`, admise par uid (section 6.2).

### 7.5 Le reste

- **Horloges** : `CLOCK_BOOTTIME` et `CLOCK_MONOTONIC` (section 5). Un serveur dort rarement, mais le code doit compiler et rester juste.
- **Surveillance des fichiers de config** (`notify`) : inotify, déjà prise en charge par la crate.
- **TLS** : `rustls-platform-verifier` lit les certificats du système (paquet `ca-certificates`).
- **Journaux** : sur la sortie d'erreur, que journald capte ; `core.log` reste possible.
- **Tests** : les tests de `nm-daemon` utilisent `/usr/bin/security`, `launchctl` et FSEvents. Il faut les répartir en tests communs et tests par plateforme, et ajouter un job Linux à la CI, plus un test d'intégration contre le serveur IMAP de test (`make imap-up`), qui tourne déjà dans un conteneur.

### 7.6 Le serveur de screening

**Son objet** est de **dépolluer l'Inbox** : un mail d'un expéditeur jamais vu part en Quarantine dès son arrivée, sans attendre qu'un Mac soit allumé.

**Ce qu'il fait.** Il fait le screening de chaque mail reçu, en permanence, et **exécute les décisions sur le stock**, y compris celles prises sur l'iPhone (section 9.4). C'est un noyau complet au sens de la section 1 : il connaît tous les mails de la boîte. Il ne se distingue du serveur complet que par ce qu'il stocke.

**Ce qu'il stocke, et ce qu'il ne stocke pas.**

| Donnée | Serveur complet | Serveur de screening |
| --- | --- | --- |
| Métadonnées des mails : `message`, `message_reference`, `message_address`, mots-clés, conversations, verdict d'authentification, provenance (`expediteurs.md`) | Oui | Oui |
| `address`, `domain`, `audit_log`, `pending_action`, état des comptes et des dossiers | Oui | Oui |
| Mails bruts (`stockage-brut.md`) | Oui | **Non** |
| Corps (`nicemailer_body.db`), pièces jointes, index plein texte | Oui | **Non** |

**Pourquoi ce découpage.** Le screening et l'exécution sur le stock ne lisent que des métadonnées. Le screening utilise les décisions, `auth_policy`, `auth_seen`, le verdict d'authentification et les `References` (`nm-store/src/reception.rs`). L'exécution sur le stock utilise les dossiers et les drapeaux (`dossiers.md`, « Décision sur un expéditeur »). Le screening a lieu à la synchro des en-têtes, sans attendre le message complet (`authentification-expediteur.md`, « Moment du calcul »), et le verdict personne ou robot se tire aussi des en-têtes.

Le serveur de screening fait donc **exactement le même screening que le serveur complet, avec le même code**, sans algorithme dupliqué ni approximation. C'est essentiel : il tourne en permanence et traite presque toujours un nouveau mail avant les Mac. Un mail qu'il a mis en Quarantine n'est plus dans l'Inbox, et les Mac ne le réexaminent pas : **son verdict est celui de tout le système**.

**Mise en route.** Un **import des en-têtes** de toute la boîte, sans bruts ni corps. Il est beaucoup plus rapide et plus léger que l'import complet : de l'ordre de quelques centaines de Mio de base pour 400 000 mails, contre plusieurs Gio avec les bruts, à mesurer. Les règles de l'import initial s'appliquent (`import-initial.md`) : les mails déjà présents ne passent pas par le screening, et les correspondants sont acceptés. **La première lecture de `config_sync` doit réussir avant le premier screening**, sinon tous les mails partiraient en Quarantine faute de décisions. Le noyau refuse de commencer et `status` dit pourquoi.

**Ce que cela demande au noyau.**

- **Un brut absent devient un état normal.** `stockage-brut.md` fait du brut la source de vérité ; la règle doit admettre une base sans bruts. L'iPhone en a le même besoin pour sa fenêtre (section 8.3) : le travail est commun.
- **La synchro s'arrête aux en-têtes** : les corps ne sont pas téléchargés (`body_state` reste à 0), il n'y a ni index plein texte, ni pièces jointes, et la purge n'a rien à faire.
- **Les méthodes qui lisent les corps renvoient une erreur explicite** : lecture d'un mail, recherche plein texte, export, IA, réponse qui cite le mail. `hello` donne le profil, pour que le CLI n'affiche que ce qui a un sens. **La lecture d'un mail n'est pas dans la première version.** C'est un confort, pas une nécessité : les décisions se prennent surtout depuis l'app ou l'iPhone. Une version ultérieure pourra lire un mail en le demandant au serveur IMAP, sans le stocker.
- **Les décisions de screening prises par le CLI** sont enregistrées, exécutées aussitôt sur le stock, comme sur le Mac, et publiées par `config_sync`. Pour décider depuis la Quarantine, le CLI montre l'expéditeur, l'objet, la date, le verdict d'authentification et la provenance, tous présents dans les en-têtes.

**Mode à blanc.** Le mode `read_only` (`dossiers.md`, « Regarder avant d'organiser ») permet de démarrer le serveur sans rien déplacer, et de vérifier qu'il suit bien la boîte avant de l'activer.

**Même binaire, autre profil (recommandé).** Le profil est un réglage de `config.toml` (`profile = "screening"` ou `"full"`) traduit en `HostConfig`. Un seul paquet, un seul CLI, une seule mise à jour. Passer du serveur de screening au serveur complet revient à télécharger les corps et les bruts, sans refaire l'import des en-têtes. L'inverse supprime les bruts et les corps.

**Sauvegardes et confidentialité.** La base ne contient ni corps ni pièces jointes, mais elle contient les expéditeurs, les destinataires et les objets de tous les mails : elle reste une donnée personnelle à protéger (section 7.2).

### 7.7 Le serveur complet sans interface graphique

C'est le noyau du Mac, sans l'app : base SQLite et mails bruts complets (`stockage-brut.md`), recherche plein texte, envoi, brouillons, IA. `HostConfig` en profil serveur (section 4.3). Il exécute les décisions en attente (section 9.4) comme un Mac.

- **Mise en route** : l'import initial de la boîte (`import-initial.md`), quelques heures et quelques Gio pour une grosse boîte. `config_sync` est obligatoire, comme pour le serveur de screening (section 9.3).
- **Interfaces** : le CLI, et la **TUI** (`nm-tui`, ratatui, client du socket), prévue par `architecture.md` mais pas encore écrite. Les deux s'utilisent par SSH. **Le noyau ne change pas pour elles** : c'est le même contrat que pour l'app.
- **À spécifier avec la TUI** (chantier de l'interface, pas du noyau) : l'affichage en texte des mails HTML, et la rédaction sans Tiptap (texte brut, Markdown ou `$EDITOR`).
- **Fichiers** : les chemins du contrat (pièces jointes, exports) désignent des fichiers du serveur. C'est cohérent, puisque le CLI et la TUI y tournent ; on les récupère par `scp`.
- **IA** : les routes HTTP fonctionnent. La route `claude_code` lance un processus, possible sous Linux si l'outil est installé.
- **Envoi par un agent MCP** : refusé, faute de source vérifiée (section 7.4).
- **Sauvegardes** : la base et les bruts sont en clair (section 7.2) ; la sauvegarde du serveur doit en tenir compte.

## 8. iPhone

### 8.1 Intégration

- **`nm-ffi`** : une crate `staticlib`, empaquetée en XCFramework, qui expose `nm-host` par une ABI C de cinq ou six fonctions : `nm_open(config_json)`, `nm_request(handle, json, callback)`, `nm_set_event_callback`, `nm_suspend`, `nm_resume`, `nm_close`. Le contrat étant déjà en JSON, une ABI minimale écrite à la main suffit : UniFFI n'apporterait des types que là où on n'en veut pas. Côté Swift, `CoreClient` obtient un second transport qui enveloppe ces appels dans des continuations.
- **Pas de** socket, `nm-signing`, `launchd`, MCP, import mbox, ni route d'IA lançant un processus. Des features Cargo les excluent du build iOS.

### 8.2 Contraintes d'iOS sur le noyau

- **Suspension.** iOS suspend l'app quelques secondes après son passage en arrière-plan. `nm_suspend` doit, dans le délai d'une tâche d'arrière-plan :
  - terminer ou annuler les écritures en cours ;
  - faire un checkpoint du WAL SQLite ;
  - fermer proprement les connexions IMAP ;
  - mettre en pause la synchro et l'IA.

  `nm_resume` relance une synchro de rattrapage.
- **Verrous de fichiers.** Si la base est un jour placée dans un conteneur d'App Group (pour une extension de partage ou un widget), iOS tue l'app qui garde un verrou de fichier en étant suspendue. Tant que la base reste dans le conteneur de l'app, ce risque n'existe pas ; c'est une raison de plus de tout fermer dans `nm_suspend`.
- **Protection des données.** La base, le WAL, les mails bruts et les pièces jointes doivent être en `NSFileProtectionCompleteUntilFirstUserAuthentication`, pour qu'un rafraîchissement d'arrière-plan fonctionne téléphone verrouillé.
- **Mémoire.** iOS tue une app qui dépasse sa limite. Avec la `HostConfig` mobile (section 4.3), il faut moins de connexions et des caches plus petits, et le noyau doit libérer ses caches à l'avertissement mémoire (`nm_memory_warning`).
- **Keychain.** Trousseau de protection des données, élément accessible après le premier déverrouillage et propre à l'appareil : les mots de passe ne vont pas dans iCloud.
- **DNS.** Il n'y a pas de `/etc/resolv.conf` lisible : la recherche des MX à l'ajout d'un compte passe par `res_query` du système ou un repli DNS sur HTTPS.

### 8.3 Synchro partielle : la vraie décision de spec

Le noyau suppose aujourd'hui un miroir complet de la boîte : bruts, corps, index plein texte. Sur iPhone, il faut :

- **une fenêtre** : les dossiers du travail quotidien (Inbox, Todo, Waiting, Quarantine), plus Sent pour reconnaître les réponses, sur N jours ou N conversations ;
- **les en-têtes d'abord**, les corps et les bruts à la demande, avec une **politique d'éviction** ; `stockage-brut.md` fait du brut la source de vérité, et cette règle doit admettre un brut absent ;
- **une recherche** locale sur la fenêtre, et éventuellement côté serveur (IMAP `SEARCH`) au-delà ;
- **un rattrapage rapide** au premier plan (CONDSTORE est déjà là ; QRESYNC réduirait encore l'échange). Ce délai est l'expérience acceptée : il doit être mesuré et avoir un objectif chiffré.

C'est une nouvelle spécification (`synchronisation-partielle.md`) et la partie la plus risquée du chantier iPhone, plus que l'extraction de `nm-host`.

### 8.4 Le screening sur iPhone

L'iPhone fait le screening des mails qu'il reçoit et permet de prendre des décisions de screening depuis la Quarantine, mais il ne peut pas exécuter une décision sur toute la boîte. C'est l'objet de la section 9, et en particulier de la section 9.4.

## 9. Le screening sur plusieurs noyaux

### 9.1 Trois opérations distinctes

| Opération | Qui la déclenche | Ce qu'elle fait | Spec |
| --- | --- | --- | --- |
| **Screening** | Le noyau, sur chaque mail reçu | Un expéditeur **sans décision** va en Quarantine ; un expéditeur décidé va dans le dossier de sa décision. S'y ajoutent la réponse dans une conversation connue, le verdict d'authentification, et le retour dans l'Inbox d'une conversation de Todo ou Waiting. | `dossiers.md`, `authentification-expediteur.md` |
| **Décision de screening** | **L'utilisateur, manuellement** | Une décision sur une adresse ou un domaine (Inbox, Newsletter, Paperwork, Banned), prise depuis la Quarantine ou ailleurs. Écrire à quelqu'un vaut aussi décision Inbox. | `dossiers.md`, « Déplacement et décision sur l'expéditeur » |
| **Exécution d'une décision sur le stock** | Le noyau qui a enregistré la décision | Range les mails **déjà reçus** de cet expéditeur selon la décision : la Quarantine vers l'Inbox pour une décision Inbox ; Quarantine, Inbox, Archive et les autres dossiers de décision vers Newsletter, Paperwork ou Banned. | `dossiers.md`, « Décision sur un expéditeur : rangement des autres mails » |

Il n'y a pas de décision automatique. Le noyau ne décide jamais à la place de l'utilisateur : il applique les décisions existantes et met le reste en Quarantine.

### 9.2 Qui fait quoi, selon l'appareil

| Opération | Mac (app) | Serveur complet | Serveur de screening | iPhone |
| --- | --- | --- | --- | --- |
| Screening | Oui, en permanence si l'option d'arrière-plan est activée | **Oui, en permanence : c'est son rôle** | **Oui, en permanence : c'est son rôle** | Oui, au premier plan, sur les mails que la synchro rapporte |
| Décision de screening | Oui | Par le CLI ou la TUI, par SSH | Par le CLI, par SSH (occasionnel) | **Oui** : c'est un usage central du compagnon |
| Exécution sur le stock | Oui, sur sa base | Oui, sur sa base | Oui, sur sa base (en-têtes) | **Sur sa fenêtre seulement** |

Les deux serveurs peuvent tourner sur un Mac Intel comme sous Debian (section 7). Tous les noyaux appliquent les mêmes règles de screening. Quand plusieurs le font sur la même boîte, les déplacements concurrents sont traités comme des succès (`synchronisation-configuration.md`, section 9) ; c'est redondant, mais sans danger.

### 9.3 Un serveur sur la boîte

La spec gère déjà plusieurs Mac sur une même boîte. Les deux serveurs sont **des noyaux complets de plus** (section 1, « Vocabulaire ») : le serveur de screening n'a ni bruts ni corps, mais il connaît tous les mails. Trois conséquences sont à écrire dans la spec :

1. **`config_sync` est obligatoire sur un serveur, des deux profils.** Sans lui, le serveur ne connaît aucune des décisions prises ailleurs : il enverrait en Quarantine tout ce que le Mac range ailleurs. Le serveur doit refuser d'appliquer les décisions d'un compte sans `config_sync`, et le dire clairement dans `status`.
2. **L'historique.** Avant son premier screening, un serveur doit connaître les expéditeurs déjà vus, les mails envoyés et les conversations connues. Le serveur complet refait pour cela l'import initial de la boîte (section 7.7) ; le serveur de screening n'en importe que les en-têtes (section 7.6).
3. **Le Mac peut cesser de tourner en arrière-plan.** L'option « Continuer à trier mes mails quand NiceMailer est fermé » perd son intérêt quand un serveur tourne.

Les deux serveurs ont un second rôle, qui découle de la section 9.4 : **ils exécutent les décisions prises sur l'iPhone**, sans attendre qu'un Mac soit allumé. Un iPhone et un serveur de screening forment ainsi un système complet, sans aucun Mac allumé.

### 9.4 Décision enregistrée, exécution différée

**Le problème.** La spec actuelle dit qu'une décision reçue par `config_sync` ne déclenche pas le rangement des anciens mails, car « le Mac qui a pris la décision les a déjà rangés sur le serveur » (`synchronisation-configuration.md`, section 7, « Lecture »). C'est faux pour l'iPhone : il ne connaît qu'une fenêtre de la boîte. Une décision Newsletter prise sur l'iPhone ne rangerait que les mails de la fenêtre ; les autres resteraient en Quarantine, dans l'Inbox ou dans l'Archive, et aucun autre noyau ne les rangerait.

**Le principe.** Une décision peut être **enregistrée sans être exécutée**. Le noyau partiel la publie comme « à exécuter » ; **le premier noyau complet qui la reçoit l'exécute** sur les mails de sa base, puis la publie comme exécutée. Un noyau complet est ici celui du Mac, du serveur complet ou du serveur de screening (section 1, « Vocabulaire »).

**Format proposé** : deux attributs de plus par entrée d'adresse ou de domaine, chacun fusionné par le maximum (ils ne font que croître) :

```json
"info@exemple.org": {
  "screening": "newsletter", "screening_at": 1765000000,
  "apply_pending_at": 1765000000,
  "applied_at": 1765000300
}
```

- `apply_pending_at` : l'horodatage de la décision qu'un noyau partiel n'a pas pu exécuter entièrement, égal à son `screening_at`.
- `applied_at` : l'horodatage de la dernière décision exécutée sur le stock par un noyau complet. C'est le `screening_at` de cette décision, pas l'heure de l'exécution.
- **Une décision est à exécuter** quand `apply_pending_at` est égal à `screening_at` et que `applied_at` est absent ou plus ancien.
- Une entrée sans ces attributs (toutes celles d'aujourd'hui, écrites par des Mac complets) n'est **pas** à exécuter : le format actuel reste valable tel quel.
- Une décision prise ensuite sur un noyau complet change `screening_at` et l'exécute aussitôt : l'ancienne attente ne correspond plus à la décision en vigueur et disparaît d'elle-même, sans écriture.

**Déroulement.**

1. **Sur l'iPhone**, l'utilisateur décide. Le noyau enregistre la décision, **l'exécute sur sa fenêtre**, pour que l'utilisateur voie le résultat tout de suite, et la publie avec `apply_pending_at`.
2. **Un noyau complet** (Mac ou l'un des deux serveurs) lit le document à sa prochaine interrogation de `nicemailer-sync` (300 s par défaut). Après l'avoir appliqué en base, il exécute chaque décision à exécuter, **avec les règles de `dossiers.md`** : vérification d'authentification, dossiers jamais touchés (Todo, Waiting, Sent, Drafts, Deleted, Junk), mails de l'Inbox marqués d'un drapeau laissés en place. Il publie ensuite `applied_at`.
3. Les mails que l'iPhone a déjà rangés sont rangés une seconde fois : déplacement concurrent, donc succès.

**Concurrence.** Si deux noyaux complets lisent le document en même temps, tous deux exécutent la décision. Les déplacements en double sont des succès, et les deux écrivent le même `applied_at` : la fusion donne le même résultat. C'est du travail en double, sans incohérence. Une élection d'un exécutant n'apporterait pas assez pour justifier sa complexité.

**Traçabilité.** Chaque mail rangé porte une ligne `move` dans `audit_log`. Elle cite la décision d'origine (sa date et l'appareil qui l'a prise) et le noyau qui l'a exécutée, avec une raison propre, par exemple `deferred_decision`, distincte d'un rangement immédiat.

**Sans noyau complet.** Si aucun Mac ni serveur ne tourne, la décision reste à exécuter. Les nouveaux mails de l'expéditeur sont déjà bien rangés à la réception, par tous les noyaux ; seul le stock attend. L'iPhone peut l'indiquer : « 3 décisions seront appliquées à tout l'historique au prochain démarrage d'un Mac ou d'un serveur ».

**Cas à couvrir dans la spec :**

- **« Écrire à quelqu'un vaut décision Inbox »** : un envoi depuis l'iPhone produit une décision Inbox à exécuter (ranger la Quarantine de ce destinataire vers l'Inbox), de la même façon.
- **Décision de domaine** : même mécanisme, sur les adresses du domaine sans décision propre.
- **Annulation** : annuler sur l'iPhone avant l'exécution rétablit la décision précédente, et l'attente disparaît d'elle-même. Annuler **après** l'exécution ne défait que la partie de l'iPhone : le rangement du stock a été fait par un autre noyau, dans son propre `audit_log`, et rétablir une décision ne déplace rien (`dossiers.md`, « Retrait d'une décision »). Il faut choisir : accepter cette limite, ou publier aussi une « annulation à exécuter », que le noyau qui a exécuté la décision rejoue d'après son `audit_log`.
- **Noyaux d'une version antérieure** : un noyau complet qui ne connaît pas ces attributs les conserve à la réécriture (section 8, « Champs inconnus »), mais n'exécute rien. Il faut au moins un noyau complet à jour sur la boîte. Faire passer le format à 2 forcerait la mise à jour : un noyau plus ancien appliquerait le document mais n'écrirait plus. C'est plus sûr, et plus contraignant.
- **`config_sync` devient obligatoire sur l'iPhone** : sans lui, ses décisions ne quittent pas le téléphone, et le stock n'est jamais rangé.

### 9.5 Le screening sur l'iPhone, avec une fenêtre partielle

L'iPhone applique les mêmes règles que les autres noyaux, avec trois points d'attention dus à sa fenêtre :

- **Les décisions** : `config_sync` les lui apporte toutes, y compris pour des adresses qu'il n'a jamais vues (« une adresse inconnue est créée », `synchronisation-configuration.md`, section 7). L'iPhone a donc la même table de décisions qu'un Mac, sans l'historique.
- **La réponse dans une conversation connue** : la règle cherche le `Message-ID` cité dans Inbox, Todo, Waiting, Archive ou Sent. Une réponse d'un inconnu à une vieille conversation archivée, hors de la fenêtre, partirait en Quarantine sur l'iPhone alors qu'un Mac la laisserait dans l'Inbox. Pour un expéditeur sans décision dont les références ne se trouvent pas dans la fenêtre, l'iPhone peut interroger le serveur (`UID SEARCH HEADER Message-ID` dans ces dossiers). C'est rare, donc peu coûteux, et cela garde le même verdict que le Mac. Il faut pour cela que la recherche de conversation connue puisse s'adresser à une autre source que la base : dans `route()` (`nm-store/src/reception.rs`), l'algorithme est mêlé aux requêtes SQL. Je propose de l'extraire dans une **fonction pure de `nm-core`**, qui reçoit des faits (décision d'adresse et de domaine, `auth_policy`, `auth_seen`, verdict, adresses de l'utilisateur) et ne demande la conversation connue que si les règles 1 à 3 n'ont pas conclu. `nm-store` fournit les faits par SQL ; l'iPhone complète par le serveur IMAP. L'algorithme se teste alors seul, sur le tableau de cas de `authentification-expediteur.md` (section 8).
- **La confiance au premier usage** : `auth_seen` se recalcule aujourd'hui à partir des mails (`synchronisation-configuration.md`, section 3), et la fenêtre de l'iPhone n'en contient qu'une partie. Avec la politique `auto`, l'iPhone livrerait un mail non authentifié d'une adresse acceptée, qu'un Mac mettrait en Quarantine si cette adresse a déjà envoyé un mail authentifié. Je propose de **synchroniser `auth_seen`** dans `config_sync` : il ne fait que passer de 0 à 1, se fusionne par le maximum et suit le même filtre de confidentialité. Les noyaux complets, qui le recalculent, n'en ont pas besoin.

Si un serveur tourne, il aura en général déjà rangé les nouveaux mails quand l'iPhone revient au premier plan. Le screening sur l'iPhone ne sert alors que dans l'intervalle, et ses déplacements en double sont sans effet.

### 9.6 Hors périmètre, pour plus tard : l'interface locale sur un noyau distant

Faire passer le socket par SSH (`ssh -L` sur un socket Unix) fonctionne techniquement, mais soulève plusieurs questions :

- l'identité du client, que la signature ne prouve plus à travers SSH ;
- les chemins de fichiers du contrat (pièces jointes, exports), qui désignent des fichiers de la machine du noyau ;
- la latence des listes ;
- la confirmation des envois demandés par un agent.

Cela mérite une spec à part.

## 10. Ordre de travail proposé

| Étape | Contenu | Débloque |
| --- | --- | --- |
| 0 | CI `cargo check` Linux, macOS x86_64 et iOS ; dépendances Apple sous `cfg` | La liste exacte de ce qui casse |
| 1 | `nm-platform` : secrets, horloges, chemins, admission | Debian, iPhone |
| 2 | **App Mac Intel** : build `x86_64`, bundle et appcast séparés | Livrable rapide, presque sans code |
| 3 | `nm-host` : extraction de `Core`, `Connection`, `HostConfig` | iPhone ; tests de contrat plus rapides |
| 4 | **Serveur Mac Intel** : `nicemailer service`, macOS minimal, mise à jour par le CLI, OAuth2 sans navigateur | Screening permanent sur un Mac dédié |
| 5 | **Serveur Debian complet** : fichier de secrets, `SO_PEERCRED`, systemd, `.deb`, CI Linux | Screening permanent sur Linux ; base pour la TUI |
| 6 | **Serveur de screening** : profil `screening` (synchro arrêtée aux en-têtes, méthodes qui lisent les corps refusées), brut absent admis par `stockage-brut.md`, import des en-têtes (section 7.6) | Screening permanent sur une machine modeste, sans import complet |
| 7 | **Décisions à exécuter** : évolution de `synchronisation-configuration.md` et de `dossiers.md`, puis exécution différée dans les noyaux complets, dont les deux serveurs (section 9.4) | Les décisions prises sur l'iPhone |
| 8 | Spec de la synchro partielle ; règles de screening en fonction pure et synchronisation de `auth_seen` (section 9.5) ; puis `nm-ffi` et la `HostConfig` mobile | Chantier interface iPhone |

Les étapes 4 et 5 partagent l'OAuth2 sans navigateur et la règle « `config_sync` obligatoire » ; les faire l'une après l'autre évite de les concevoir deux fois. L'étape 3 peut avancer en parallèle des étapes 4 et 5.

L'étape 6 réutilise tout le socle Debian de l'étape 5. Son « brut absent » prépare la fenêtre partielle de l'iPhone (étape 8).

L'étape 7 doit être livrée dans les noyaux complets **avant** l'app iPhone : sinon les premières décisions prises sur l'iPhone ne seraient jamais exécutées sur le stock. Elle se teste entièrement sans iPhone, avec deux noyaux dont l'un simule une fenêtre partielle.

## 11. Décisions à prendre

1. Version minimale de macOS pour le serveur Mac Intel : 11 (proposé) ou plus ancienne.
2. Serveur Mac Intel : accepter l'ouverture de session automatique (sans FileVault), ou une ouverture manuelle après chaque redémarrage.
3. Secrets sous Debian : la recommandation de la section 7.2 (fichier chiffré par systemd-creds, repli en clair, `password_command` en option).
4. OAuth2 sans navigateur : device code pour Microsoft et URL de redirection collée en repli.
5. Mises à jour des serveurs : commande `nicemailer update`, Homebrew sur Mac, paquet `.deb` sous Debian.
6. Serveur de screening (section 7.6) : même binaire avec un profil (proposé), ou binaire séparé. La lecture d'un mail est écartée de la première version.
7. Décisions à exécuter (section 9.4) : le format proposé (`apply_pending_at`, `applied_at`) ; le passage ou non au format 2.
8. Annulation sur l'iPhone d'une décision déjà exécutée par un autre noyau : accepter la limite, ou publier une annulation à exécuter.
9. Réponse dans une conversation connue hors de la fenêtre de l'iPhone : interroger le serveur IMAP (proposé), ou accepter un verdict différent de celui du Mac.
10. Confiance au premier usage sur l'iPhone : synchroniser `auth_seen` dans `config_sync` (proposé), ou accepter une protection affaiblie contre l'usurpation (section 9.5).
