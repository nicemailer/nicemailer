# NiceMailer : analyse d'une version multiplateforme (iPhone d'abord)

Statut : analyse, décembre 2026. Aucune décision n'est prise ici ; ce document prépare celle du framework de la version iPhone.

Mise à jour du 23 décembre 2026 : `analyse-interface-rust.md` compare GPUI, GPUI Kit et Rune avec des mesures. Il corrige les sections 4 et 5.3 (web view, contributeurs de Rune, support d'iOS par GPUI). La recommandation pour l'iPhone ne change pas.

## 1. Question posée

Rune (https://github.com/anomalyco/rune) serait-il un bon outil pour une version multiplateforme de NiceMailer ? La prochaine cible est l'iPhone ; Android, Windows et Linux sont moins prioritaires. Les autres options envisagées sont SwiftUI (si l'on se limite à l'iPhone), un framework à base de technologies web comme Tauri, et un autre framework 100 % Rust comme GPUI.

### Hypothèses retenues

| Sujet | Réponse |
| --- | --- |
| Avenir de l'app macOS | Pas encore décidé : rester en Swift ou passer à une UI commune. |
| Rôle de l'iPhone | Compagnon de tri : lire, trier (Inbox, Todo, Waiting…), répondre vite ; réglages et fonctions avancées restent sur Mac. |
| Notifications et serveur | Pas de serveur. On accepte le délai d'une connexion au retour de l'app au premier plan pour télécharger les nouveaux mails. |
| Licence | Seul auteur : une exception App Store à l'AGPL ou une double licence est possible. |

## 2. Réponse courte

**Pas Rune pour l'iPhone, en tout cas pas aujourd'hui.** Recommandation : **SwiftUI pour l'iPhone**, avec un package Swift commun au Mac et à l'iPhone pour le code qui n'utilise pas AppKit, et un **noyau Rust intégré au processus de l'app** (sans daemon).

Le choix pour Windows et Linux peut attendre : sur ces systèmes, l'architecture actuelle (daemon et socket) fonctionne telle quelle, et n'importe quelle interface pourra s'y brancher. Rune y sera réévalué.

Le choix du framework d'interface n'est pas le plus gros chantier : l'essentiel du travail pour iOS est dans le noyau, et il est le même quelle que soit l'option retenue (section 6).

## 3. État actuel de NiceMailer

| Élément | Constat | Conséquence pour iOS |
| --- | --- | --- |
| Noyau Rust | ~85 000 lignes de code, 10 crates, aucune dépendance vers une interface | Portable : c'est l'atout principal du projet. |
| Contrat | JSON-RPC 2.0 sur socket Unix, servi par `nm-daemon` lancé par launchd (`architecture.md`, sections 3 et 5) | iOS n'a ni daemon ni LaunchAgent : le noyau doit tourner dans le processus de l'app. |
| `nm-daemon` | Pas un simple transport : `main.rs` (~3 000 lignes), `ai.rs` (~2 300), `drafts.rs`, `setup.rs`, `sync.rs` portent de la logique | La répartition des appels doit être extraite dans une bibliothèque indépendante du transport. |
| App Swift | ~40 000 lignes de code ; `Models.swift`, `AppModel+Compose`, `AppModel+Sync`, `AppModel+Workflow`, `AI.swift`, `MailFrame.swift` n'utilisent pas AppKit | Une bonne part est réutilisable en SwiftUI iOS. |
| Interface | Pensée pour le clavier : `InterfaceController` (~4 200 lignes) et `Keymap` routent les touches | Ne se transpose pas au tactile, quel que soit le framework : l'interface iPhone est à concevoir de zéro. |
| Affichage des mails HTML | Le noyau prépare le HTML pour une web view (schéma `nm-remote://`, `data-nm-tail`, `docs/core-library.md`), affiché dans une `WKWebView` | Le framework retenu doit savoir afficher une web view. |
| Éditeur | Tiptap (TypeScript) dans une `WKWebView`, avec son protocole (`apps/editor/PROTOCOL.md`, `edition.md`) | Même contrainte : une web view est nécessaire. |
| Synchronisation de la configuration | Via un dossier IMAP de la boîte (`synchronisation-configuration.md`) | L'iPhone peut y participer comme un Mac de plus : les décisions de tri prises sur le téléphone se propagent. |

Le principe « aucune logique métier côté Swift » (`architecture.md`, section 2) est ce qui permet de choisir l'interface iPhone sans toucher à la logique métier.

## 4. Rune

### 4.1 Faits (dépôt consulté le 6 décembre 2026)

- Framework d'interface en Rust, rendu GPU par son propre moteur (texte, mise en page Taffy, animations), pour macOS, Windows, Linux, iOS, Android et le web.
- **Créé le 22 octobre 2026**, soit six semaines avant cette analyse. **Aucune release** : il faut épingler une révision git de la branche `dev`.
- **Un seul contributeur humain**, plus des bots. Le projet n'accepte pas de pull requests : les issues sont traitées par des agents. Environ 4 000 issues en six semaines.
- **Évolution extrêmement rapide** : les 200 derniers commits couvrent environ 36 heures ; le `CHANGELOG.md` liste les changements de comportement à chaque révision.
- Le `Cargo.toml` d'une app doit remplacer winit, wgpu-hal, naga, parley et accesskit par les versions patchées de Rune (`[patch.crates-io]`), toutes à la même révision.
- Licence MIT, compatible avec l'App Store. Environ 9 700 étoiles.

### 4.2 Points forts pour NiceMailer

- Écrit en Rust : le noyau serait appelé directement, sans passerelle entre langages.
- Support iOS sérieux sur le papier (`IOS.md`) :
  - saisie native (`UITextInput`, autocorrection, dictée, poignées de sélection, menu d'édition) ;
  - VoiceOver, safe area, hauteur du clavier, haptique ;
  - feuille de partage, Keychain, sélecteurs de documents, liens entrants.
- Intégrable dans SwiftUI (`RuneHostView`) : une app hybride est possible.
- Outils sans écran (rendu en PNG, arbre d'éléments, entrées scriptées), proches de la façon dont NiceMailer teste ses scénarios d'interface, et adaptés au travail avec des agents.

### 4.3 Ce qui l'exclut aujourd'hui pour un client mail

1. **Pas de web view.** L'issue « *Native web view element* » est ouverte. L'import HTML de `rune-edit` ne gère que les marques en ligne (`<b>`, `<i>`, `<u>`…), pas le HTML d'un mail (tableaux, CSS). On perdrait l'affichage des mails HTML et l'éditeur Tiptap commun avec le Mac. Superposer une `WKWebView` native annulerait l'intérêt d'un framework entièrement Rust.
2. **Des bases manquent sur iOS** : la pile de navigation (écran poussé, bouton retour, retour par glissement depuis le bord) et l'audit d'accessibilité WCAG sont des issues ouvertes.
3. **Contrôles dessinés par Rune, pas par iOS** : c'est un choix assumé (`PLAN.md` : « *apps carry their own token-driven design language* »). Sur iPhone, les utilisateurs attendent les actions par glissement, les barres de navigation et les matériaux d'iOS 26.
4. **Risque projet élevé** : un seul mainteneur et une API qui change tous les jours. NiceMailer met la robustesse en priorité ; chaque mise à jour de Rune serait une migration.

### 4.4 Verdict

Rune est impressionnant pour son âge, mais trop jeune, et il lui manque une brique centrale pour un client mail. **À réévaluer pour Windows et Linux dans 6 à 12 mois**, avec des critères précis :

- des versions publiées et une API qui ne casse plus à chaque révision ;
- un élément web view ;
- plus d'un mainteneur.

## 5. Les autres options

### 5.1 SwiftUI (recommandé)

- **Réutilisation** : un package Swift commun (par exemple `NiceMailerKit`) avec `Models`, `AppModel*`, `CoreClient`, `MailFrame`, `EditorWebView`, la localisation et une partie des thèmes. Estimation : 30 à 40 % du Swift actuel.
- **Mails HTML et éditeur** : `WKWebView` existe sur iOS ; l'affichage HTML et Tiptap fonctionnent avec des adaptations modestes.
- **Expérience native** : `List` avec actions par glissement, `NavigationStack`, Quick Look, `ASWebAuthenticationSession` pour OAuth2, `BGAppRefreshTask`.
- **Un seul langage d'interface**, déjà utilisé par l'app Mac.
- **Inconvénient** : rien pour Android, Windows et Linux. Ce choix n'en ferme aucun : le noyau et son contrat restent portables.

### 5.2 Tauri 2

- **Avantages** :
  - iOS et Android pris en charge depuis la version 2.0 (octobre 2024) ;
  - le noyau Rust tourne directement dans le processus ;
  - Tiptap et l'affichage HTML sont naturels dans ce modèle ;
  - une seule interface pour toutes les plateformes.
- **Inconvénients** :
  - interface moins native sur iPhone (défilement, transitions, glissements imités) ;
  - support mobile moins mûr que le support desktop ;
  - réécriture des ~40 000 lignes d'interface en TypeScript, qui deviendrait le langage principal de l'interface.
- **Sécurité** : le HTML non fiable des mails serait affiché dans la même web view que l'app, qui peut appeler le noyau. Il faudrait des iframes isolées et une CSP stricte ; une faille XSS dans un mail donnerait accès aux commandes du noyau.
- **Bonne option si** l'on décide un jour d'une seule interface partout, en acceptant un rendu moins natif.

### 5.3 GPUI

- Framework de Zed. À notre connaissance, il vise macOS, Linux et Windows, **sans iOS ni Android** (à vérifier au moment de la décision).
- Pas de web view ; API guidée par les besoins de Zed, peu documentée.
- **Écarté pour l'objectif iPhone.**

### 5.4 Options non citées

- **Flutter avec flutter_rust_bridge** : mûr sur mobile et sur toutes les plateformes, mais le Dart ajouterait un quatrième langage.
- **Kotlin/Compose Multiplatform** : même objection.
- **Dioxus** (mode web view) : proche de Tauri.

Aucune ne l'emporte sur SwiftUI pour la priorité iPhone.

### 5.5 Synthèse

| Critère | SwiftUI | Tauri 2 | Rune | GPUI |
| --- | --- | --- | --- | --- |
| iPhone aujourd'hui | Oui, natif | Oui | Oui, incomplet | Non |
| Mails HTML et Tiptap | `WKWebView` | Natif (web) | Absent | Absent |
| Rendu natif iOS | Complet | Imité | Dessiné par Rune | — |
| Android, Windows, Linux | Non | Oui | Oui | Windows, Linux |
| Réutilisation du Swift existant | 30 à 40 % | Aucune | Aucune | Aucune |
| Maturité et risque | Faible risque | Moyen | Élevé | Élevé |
| Langages | Rust, Swift, TS (éditeur) | Rust, TS | Rust (éditeur à réécrire) | Rust |

## 6. Le vrai chantier : un noyau utilisable sur iOS

Ce travail est commun à toutes les options.

1. **Un noyau sans daemon.** Extraire la répartition des appels de `nm-daemon` dans une crate de bibliothèque, compilée en `staticlib` et XCFramework, qui expose `call(json) -> json` et un rappel pour les événements.
   - Garder le contrat JSON maintient « un seul contrat » : le CLI continue de tester exactement ce que voit l'app, et le coût de la sérialisation dans le processus est négligeable.
   - `CoreClient` aurait deux transports : le socket sur Mac, l'appel direct sur iOS.
2. **Le cycle de vie iOS.** iOS suspend l'app quelques secondes après son passage en arrière-plan. Le runtime tokio, SQLite en mode WAL et les connexions IMAP doivent supporter la suspension. La **synchro de rattrapage au retour au premier plan** fait l'expérience acceptée (section 1) : elle doit être rapide et mesurée.
3. **Moins de mails sur le téléphone.** Un miroir de 400 000 mails n'y a pas sa place : il faut une fenêtre (par date ou par dossier : Inbox, Todo, Waiting) et des corps téléchargés à la demande.
4. **Le tri sur iPhone.** Avec `config_sync`, le téléphone lit et écrit les décisions de tri. Il peut aussi trier lui-même au premier plan : `synchronisation-configuration.md` parle aujourd'hui d'« un Mac allumé » et doit être étendu.
5. **Ce qui disparaît sur iOS** : la vérification de signature des clients (`rights.rs`, `nm-signing`), le CLI, le MCP, Sparkle et le LaunchAgent. Le Keychain via `security-framework` fonctionne sur iOS, avec des groupes d'accès différents.
6. **Les tests.** Le lanceur de scénarios `.uiscript` dépend fortement d'AppKit (`UIScript.swift`). Il faudra un équivalent iOS dans le simulateur (portage du lanceur ou XCUITest) pour tester chaque fonctionnalité d'interface deux fois, comme sur Mac.
7. **La licence.** Ajouter une exception App Store à l'AGPL, ou une double licence, avant d'accepter toute contribution externe.

## 7. Ordre de travail proposé

1. Écrire la spécification iOS : périmètre du compagnon de tri, fenêtre de mails conservés, synchro au premier plan, tri.
2. Rendre le noyau utilisable dans le processus, avec un mode du CLI qui l'appelle de la même façon pour tester ce chemin.
3. Créer le package Swift commun, en séparant le code propre au Mac du code partagé.
4. Construire l'interface iPhone minimale : listes Inbox, Todo et Waiting, lecture dans une `WKWebView`, tri par glissement, réponse rapide avec Tiptap, recherche.
5. Laisser Windows et Linux pour plus tard : ils gardent le daemon tel quel, et le choix entre Rune et Tauri se fera à ce moment.

Pour se faire une idée de Rune sans engagement, un essai d'un à deux jours suffit : une liste de conversations alimentée par le vrai noyau, rendue sans écran. Il ne doit pas être sur le chemin critique.
