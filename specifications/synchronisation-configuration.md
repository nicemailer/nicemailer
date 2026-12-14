# NiceMailer : synchronisation de la configuration entre Mac

Statut : validé (révision du 2026-12-05 : journal de mises à jour et stock, auteurs, priorité de l'utilisateur sur le noyau, titres de conversation ; voir `revue-synchronisation-configuration.md`). Complète `dossiers.md` (screening) et `modele de donnees.md`.

## 1. Objet

Ce document spécifie comment plusieurs Mac utilisant NiceMailer sur une même boîte partagent leurs décisions de screening et la configuration de cette boîte.

Deux cas d'usage :

1. **Un utilisateur, plusieurs Mac** : un ordinateur au bureau, un autre à la maison, qui travaillent sur les mêmes boîtes.
2. **Une boîte fonctionnelle partagée** (contact, info, support) traitée par plusieurs personnes, chacune sur son Mac.

Le produit s'adresse à des individus et à de petites structures. La synchronisation reste donc volontairement simple, en « best effort », et ne traite que le cas normal (« happy path ») : ceux qui partagent une boîte se font confiance.

### Ce qui reste hors périmètre

- **Mac éteint.** Le screening n'a lieu que si un noyau NiceMailer tourne sur au moins un Mac connecté à la boîte. Quand aucun ne tourne, les mails restent dans l'Inbox du serveur et sont triés au prochain démarrage. C'est le comportement attendu.
- **Règles Sieve.** Générer des règles Sieve côté serveur est écarté : les capacités du serveur distant sont inconnues (ManageSieve absent, extensions variables), Sieve ne sait pas exploiter le verdict d'authentification (`authentification-expediteur.md`), et la plupart des utilisateurs perdraient toute traçabilité sur ce que fait le serveur.
- **Authentification des auteurs.** Le nom d'un auteur est déclaré par le Mac qui écrit (section 8). Pour écrire dans le dossier de synchronisation, il faut déjà avoir accès à la boîte ; un accès compromis pose des problèmes bien plus graves que la synchronisation.
- **Dossier apparu plus tard.** La présence du dossier de synchronisation n'est examinée qu'à l'ajout du compte (section 7). Un collègue qui active la synchronisation ensuite ne l'active pas sur les autres Mac.

## 2. Principes

- **La configuration est stockée sur le serveur IMAP de chaque boîte**, dans un dossier dédié. Aucun service tiers, aucun compte Apple ou NiceMailer n'est nécessaire.
- **Un journal de petits messages.** Chaque Mac dépose des messages de mise à jour (*update*) qui ne contiennent que ses propres modifications récentes. De temps en temps, un Mac compacte les plus anciens dans un message unique, le *stock*. Un Mac ne télécharge donc d'ordinaire que quelques Ko.
- **Activation par compte** (clé `config_sync` du compte dans `accounts.toml`). Désactivée par défaut, sauf si la boîte est déjà synchronisée par un autre Mac quand on l'ajoute : elle est alors activée d'office (section 7).
- **Chaque Mac est identifié par un nom d'auteur** (clé `config_sync_author`), qui accompagne chacune de ses modifications : l'historique montre qui a décidé quoi, et l'utilisateur peut refuser les modifications d'un auteur (section 8).
- **La dernière modification l'emporte, entrée par entrée**, avec deux exceptions : une décision prise par le noyau (`core`) perd toujours contre une décision de l'utilisateur, même plus ancienne, et une date dans le futur est rejetée (section 5). Il n'y a ni poste principal, ni mode lecture seule, ni résolution manuelle des conflits.
- **Les décisions de screening ont une portée globale.** Une adresse a la même décision sur toutes les boîtes (`address` et `domain` restent communes à tous les comptes). Une décision prise sur une boîte partagée s'applique donc aussi aux boîtes personnelles, et inversement. Une adresse classée différemment selon la boîte est un cas jugé marginal pour la cible du produit.
- **Confidentialité : une boîte ne reçoit que les décisions sur des adresses qu'elle a déjà vues** (section 6). Le carnet d'adresses complet n'est jamais divulgué à une boîte où l'on collabore ponctuellement.
- **Best effort.** Les Mac convergent en quelques minutes. Pendant ce délai, un Mac peut encore trier selon une règle périmée ; ce n'est pas corrigé après coup (section 10).

## 3. Contenu synchronisé

| Synchronisé | Clé de l'entrée | Remarque |
| --- | --- | --- |
| Décision de screening d'une adresse | adresse | Soumis au filtre de confidentialité |
| Décision de screening d'un domaine | domaine | Soumis au filtre de confidentialité |
| Acceptation automatique d'une adresse (`correspondent`) : l'utilisateur lui a écrit | adresse | Un fait, pas une décision : elle perd toujours contre une décision (section 5) ; même filtre |
| `auth_policy` d'une adresse | adresse | Choix de l'utilisateur, comme le screening ; même filtre |
| Provenance forcée d'une adresse (`sender_kind_user`, `expediteurs.md`) | adresse | Choix de l'utilisateur ; même filtre. Le verdict calculé ne l'est pas : il se recalcule à partir des messages |
| Rôle des dossiers (Archive → « Archives », Junk → « Spam »…), dont les dossiers du workflow créés par NiceMailer | rôle | Propre à la boîte |
| Tags : nom et couleur associés à un mot-clé IMAP | mot-clé | Propre à la boîte (`tag.account_id`) |
| Titre d'une conversation (`thread.custom_subject`, `ui.md`, « Titre privé d'une conversation ») | `Message-ID` d'un mail de la conversation | Propre à la boîte ; visible de tous ceux qui la partagent (section 7, « Titres de conversation ») |
| Groupes de contacts : nom, couleur, position | `sync_key` du groupe | Commun à tous les comptes ; soumis au filtre (section 6, `groupes.md`) |
| Appartenance d'une adresse à un groupe | `sync_key` et adresse | Soumis au filtre de confidentialité |

| Non synchronisé | Raison |
| --- | --- |
| Rôle proposé automatiquement à la découverte d'un dossier (daté `0`) | Chaque Mac voit les mêmes dossiers et fait les mêmes propositions |
| Identifiants, serveurs, références Keychain | Secrets et paramètres propres au poste |
| Réglages de `config.toml` et d'`accounts.toml` (généraux et par compte) | Le noyau ne modifie jamais ces fichiers de lui-même : un fichier que l'utilisateur versionne dans Git ne doit pas changer sans lui. Seules les commandes du contrat les écrivent (`configuration.md`, section 10). Les mêmes réglages sur plusieurs Mac s'obtiennent en versionnant `config.toml` (`configuration.md`, section 8) |
| `auth_seen` | Se recalcule à partir des messages, qui sont les mêmes sur tous les Mac |
| Signature, nom d'affichage de l'expéditeur | Propres à chaque personne sur une boîte partagée |
| Option « continuer à trier mes mails quand NiceMailer est fermé », préférences d'affichage | Propres au poste |
| `address.name` (nom d'affichage d'un contact) | Pas une décision de screening ; à reconsidérer si le besoin apparaît |
| Liste des auteurs refusés | Choix de chaque Mac (section 8) |

## 4. Stockage sur le serveur

### Le dossier

- Nom : `nicemailer-sync`, au premier niveau de l'espace de noms personnel du serveur. Le préfixe et le séparateur sont ceux annoncés par le serveur (par exemple `INBOX.nicemailer-sync` sur certains Dovecot ou Courier).
- Le nom est volontairement technique, en minuscules et avec un tiret, pour ne pas entrer en collision avec un dossier `NiceMailer` que l'utilisateur aurait créé lui-même. Le tiret ne demande aucun encodage IMAP.
- Les messages du dossier qui ne portent pas l'en-tête `X-NiceMailer-Config` sont ignorés et jamais supprimés.
- En base, ce dossier a le rôle `config` (`folder.role`).
- Il est **exclu de tout le reste** : pas de screening, pas de ligne `message`, pas de conversation, pas d'index plein texte, pas d'événement, pas d'exposition aux clients. Le moteur lit ses messages directement par `UID FETCH`.

### Les messages

Le dossier contient deux sortes de messages :

- des **updates** : les modifications faites sur un Mac depuis son dernier envoi, **au plus 100 entrées** et 64 Ko de JSON par message ;
- **un stock** : la fusion de tous les updates déjà compactés (section 7, « Compaction »). Il en existe normalement un seul ; deux stocks peuvent coexister après deux compactions simultanées, ce qui est un état normal. Taille maximale : 8 Mo de JSON.

Chaque message :

- porte l'en-tête `X-NiceMailer-Config: 1`, où `1` est la **version du format**. C'est le seul endroit où figure la version ;
- a pour objet `<horodatage>_<type>_<auteur>`, par exemple `1765000000_update_bob` ou `1765000000_stock_alice`. L'horodatage est la date de création du message, en secondes Unix UTC ; le type est `update` ou `stock` ; l'auteur est le `config_sync_author` du Mac qui l'écrit. L'horodatage et le type ne contiennent jamais de `_` : l'auteur est tout ce qui suit le deuxième `_`, et peut lui-même en contenir (`1765000000_update_jean_martin`). Un auteur non ASCII est encodé selon la RFC 2047, comme tout objet ;
- contient un court texte expliquant ce qu'est ce message, en anglais puis en français, et une pièce jointe `nicemailer-config.json` (`application/json`) ;
- a pour expéditeur `NiceMailer <sync@nicemailer.invalid>` : un domaine `.invalid` (RFC 2606) ne peut pas exister, aucune réponse ne peut partir ;
- est marqué `\Seen`, pour ne pas compter dans les non-lus d'un autre client ;
- n'est jamais envoyé : il est déposé par `APPEND`.

Un message dont l'objet ne suit pas ce modèle, dont la pièce jointe est absente ou n'est pas du JSON valide, ou qui dépasse la taille maximale, est **illisible** (section 9).

### Format du JSON

Chaque attribut synchronisé est accompagné de sa date (`_at`, secondes Unix UTC) et de la source interne qui l'a modifié (`_by` : `app`, `cli`, `tui`, `web`, `mcp` ; jamais `core`). Dans le stock, il porte en plus son auteur (`_author`) : le stock mélange les entrées de plusieurs Mac, alors qu'un update ne contient que celles de l'auteur de son objet.

Un update :

```json
{
  "addresses": {
    "info@banque.example":     {"screening": "newsletter", "screening_at": 1765000000, "screening_by": "app"},
    "releve@banque.example":   {"screening": "paperwork",  "screening_at": 1765000100, "screening_by": "app",
                                "auth_policy": "required", "auth_policy_at": 1765000100, "auth_policy_by": "app"},
    "ami@maison.example":      {"correspondent": true,     "correspondent_at": 1765000150, "correspondent_by": "app"},
    "ancien@example.org":      {"screening": null,         "screening_at": 1765000200, "screening_by": "cli"}
  },
  "domains": {
    "promo.example":           {"screening": "banned",     "screening_at": 1765000300, "screening_by": "app"}
  },
  "folder_roles": {
    "archive": {"value": {"path": "Archives"}, "at": 1765000400, "by": "app"}
  },
  "tags": {
    "client":  {"value": {"name": "Client", "color": "#3b82f6"}, "at": 1765000500, "by": "app"},
    "urgent":  {"value": null, "at": 1765000600, "by": "mcp"}
  },
  "groups": {
    "g_3fa9c2d41b0e7a55": {"value": {"name": "VIP", "color": "#f59e0b", "position": 0}, "at": 1765000700, "by": "app"}
  },
  "group_members": {
    "g_3fa9c2d41b0e7a55": {
      "patron@entreprise.example": {"value": {"member": true}, "at": 1765000800, "by": "app"}
    }
  },
  "thread_titles": {
    "a1b2c3@mail.example.com": {"value": {"title": "Payer la facture de mars"}, "at": 1765000900, "by": "app"},
    "d4e5f6@mail.example.org": {"value": null, "at": 1765001000, "by": "app"}
  }
}
```

Dans un stock, la même structure, chaque attribut ou entrée portant en plus `_author` (adresses, domaines) ou `author` (autres sections), par exemple `"screening_author": "bob"`.

Règles du format :

- **Adresses et domaines** : la fusion se fait **attribut par attribut**. Tout attribut `foo` va avec `foo_at`, `foo_by` et, dans le stock, `foo_author`. Un attribut inconnu qui suit ce modèle se fusionne donc comme les autres. Un nom d'attribut ne se termine donc jamais par `_at`, `_by` ou `_author`. La provenance forcée (`address.sender_kind_user`) s'appelle `sender_kind` dans le JSON.
- **`correspondent`** (adresses) vaut toujours `true` ; toute autre valeur est rejetée. `correspondent_at` est la date de publication et `correspondent_by` la source qui a écrit à l'adresse, `app` si c'est le noyau qui l'a relevé. Une version qui ne connaît pas cet attribut le conserve dans le stock comme tout attribut inconnu : le format ne change pas de numéro.
- **Autres sections** : l'entrée est remplacée **en bloc**. `value` porte tous ses champs, connus ou non ; `at`, `by` et `author` valent pour toute l'entrée.
- **Une valeur `null` est une suppression** (une « pierre tombale ») : la décision, le rôle, le tag, le groupe ou le titre a été retiré à cette date. Sans elle, une entrée supprimée sur un Mac reviendrait depuis un autre. Les pierres tombales ne sont jamais purgées : leur taille est négligeable.
- **Les clés sont normalisées** avant d'être écrites ou comparées : adresses et domaines en minuscules, domaines internationalisés en Unicode NFC (pas en punycode). La normalisation se fait à l'entrée et à la sortie du format : la base garde ses adresses telles que l'ingestion les écrit (en minuscules). Un `Message-ID` est écrit sans chevrons, tel quel (`message.message_id_hdr`) : il se compare à la casse près.
- **Les champs et sections inconnus** sont conservés tels quels par la compaction.
- **Toute section future suit la même forme** : une table clé → entrée, où une entrée qui porte `at` se fusionne en bloc et toute autre attribut par attribut. Un Mac plus ancien fusionne ainsi correctement une section qu'il ne comprend pas.
- **Auteur d'un update** : à la lecture, chaque entrée reçoit l'auteur de l'objet, même si le JSON en annonce un autre. Une entrée de stock sans auteur reçoit celui de l'objet du stock.

## 5. Fusion

La fusion porte sur chaque entrée indépendamment, et pour une adresse ou un domaine sur chaque attribut.

1. **Une décision de l'utilisateur l'emporte toujours sur une décision automatique.** En base, une décision automatique porte la date `0` (`date_screening_modified = 0`, de même `date_role_modified = 0` pour un rôle proposé) : elle perd donc contre toute décision datée, locale ou reçue, et n'est jamais publiée comme une décision (voir « Décisions automatiques »). C'est la date, et non la source, qui la reconnaît : un correspondant accepté parce qu'on lui a écrit depuis le téléphone a la source `imap`, ou celle du client qui a envoyé. Le noyau ne prend jamais de décision automatique sur une adresse qui en a déjà une, pierre tombale comprise (`import-initial.md`). Annuler (`z`) une première décision rend « aucune décision » (date NULL) ; annuler une décision de l'utilisateur est une nouvelle modification, datée comme telle.
2. L'entrée la plus récente l'emporte.
3. À date égale, la plus grande valeur l'emporte, comparée sur sa sérialisation JSON canonique (clés triées, sans espaces), `null` étant la plus petite. À valeur égale, le plus grand auteur dans l'ordre lexicographique, puis la plus grande source (`_by`), puis la plus grande entrée entière en JSON canonique. Ce départage arbitraire rend l'ordre total : deux versions différentes d'une entrée ne sont jamais à égalité, et tous les Mac aboutissent au même résultat.

La fusion donne le même résultat quel que soit l'ordre dans lequel on fusionne les messages, et fusionner deux fois le même message ne change rien. C'est ce qui permet de relire un stock à tout moment, et de laisser coexister deux stocks.

### Décisions automatiques

Accepter un correspondant est une décision automatique : l'utilisateur lui a écrit. Les autres Mac ne peuvent pas toujours la prendre seuls. Le mail envoyé peut se trouver dans un compte d'archives importé d'un mbox, qui n'existe que sur un Mac, ou sur une autre boîte. Sans partage, le prochain mail de cette personne part en Quarantine sur l'autre Mac, et donc sur le serveur pour tous.

- **Publiée comme un fait.** L'acceptation voyage dans l'attribut `correspondent` de l'adresse, distinct de `screening`. Un `screening` daté `0` ne conviendrait pas : les versions antérieures le rejettent, et leur compaction l'effacerait du stock.
- **Appliquée seulement dans le vide.** À la réception, une adresse sans aucune décision reçoit `inbox` datée `0`, comme si ce Mac l'avait acceptée lui-même. Une adresse qui a une décision, automatique ou non, ou une pierre tombale, n'est pas modifiée, quelles que soient les dates. Toute décision de l'utilisateur, même plus ancienne, l'emporte ensuite.
- **Jamais retirée.** Un fait n'a pas de pierre tombale. Pour refuser quelqu'un, l'utilisateur prend une décision.
- **Publiée une fois.** Une acceptation reçue d'un autre Mac n'est pas republiée. Si ce Mac s'apprêtait à publier la même, elle quitte sa file.
- **Confirmer.** Choisir Inbox pour une adresse acceptée automatiquement en fait une décision de l'utilisateur : même valeur, datée, donc publiée comme telle. Rien n'est à annuler si aucun mail n'a été rangé : l'adresse était déjà acceptée.
- « Annuler ses décisions » (section 8) retire aussi les acceptations reçues de l'auteur, par une pierre tombale.

### Dates

- **Modification locale** : elle prend la date `max(maintenant, date_existante + 1)`. Une action de l'utilisateur l'emporte ainsi toujours sur ce que le Mac connaissait avant, même si un autre Mac a écrit une date en avance.
- **Date dans le futur** : la référence est l'`INTERNALDATE` du message, posé par le serveur à l'`APPEND`. C'est la seule horloge commune à tous les Mac. Un message dont l'horodatage d'objet, ou une entrée dont la date, dépasse son `INTERNALDATE` de plus de 300 s est **rejeté** et journalisé. Une date ancienne n'est jamais rejetée : elle perd simplement contre une entrée plus récente, ce qui préserve les décisions d'un Mac resté hors ligne.
- **Mac en avance.** Après un `APPEND`, le Mac relit l'`INTERNALDATE` de son message (UID donné par `APPENDUID`). Si les autres Mac vont le rejeter, il le supprime, garde ses entrées à publier, signale à l'utilisateur que son horloge est en avance, et réessaie plus tard : dès que l'heure du serveur a rattrapé les dates, le message est accepté. Aucune décision n'est perdue.

## 6. Confidentialité

Une entrée d'adresse n'est publiée dans une boîte que si **l'adresse a été vue dans cette boîte** : elle a été expéditeur ou destinataire d'au moins un message du compte. La table `config_sync_seen` retient les adresses vues dans chaque boîte synchronisée ; une adresse vue le reste, même si ses messages sont supprimés.

**Première apparition.** Ce qui a été décidé sur une adresse avant qu'elle ne soit vue dans la boîte est publié dès son premier mail : décision, acceptation automatique, `auth_policy`, provenance forcée, règle de son domaine, appartenances à des groupes. La date publiée est celle de la décision, pas celle du mail.

**Limite : le premier mail.** Les autres Mac peuvent le trier avant de recevoir la décision, et donc le mettre en Quarantine. Il y reste (section 7, « Lecture »), mais les suivants arrivent au bon endroit. Publier d'avance des adresses jamais vues dans la boîte l'éviterait, au prix du carnet d'adresses complet : écarté.

Une entrée de domaine n'est publiée que si au moins une adresse de ce domaine ou de l'un de ses sous-domaines a été vue dans la boîte.

Une appartenance à un groupe n'est publiée que si l'adresse a été vue dans la boîte. Un groupe (création, renommage, couleur, suppression) n'est publié que si au moins un de ses membres, actuel ou retiré, a été vu dans la boîte : les collègues d'une boîte partagée ne voient pas un groupe « Famille » sans rapport avec elle (`groupes.md`, section 4).

Les rôles de dossiers, les tags et les titres de conversation sont propres à la boîte et ne sont pas filtrés.

**Pas de republication d'une boîte à l'autre.** Une décision reçue par la boîte A s'applique à toutes les boîtes du Mac (portée globale), mais n'est jamais republiée dans la boîte B. Chaque message ne contient ainsi que des entrées de son auteur. Limite assumée : un Mac qui ne synchronise pas la boîte A ne reçoit pas les décisions prises sur A.

Conséquence assumée de la portée globale : sur une boîte partagée, les collègues voient la décision que j'ai prise pour une adresse qui y a écrit (par exemple que `releve@banque.example` va dans Paperwork), et une décision d'un collègue s'applique à mes autres boîtes. Une acceptation automatique leur apprend de plus que j'ai écrit à cette adresse, peut-être depuis une autre boîte. L'adresse elle-même leur est déjà visible, et aucun mail n'est publié.

## 7. Déroulement

### Ajout d'un compte

À l'ajout d'un compte (`test_account` puis `add_account`, `plan-imap.md`), le noyau cherche le dossier `nicemailer-sync` dans la liste des dossiers du serveur.

**Le dossier existe** : la boîte est déjà synchronisée par d'autres Mac.

- La synchronisation est activée : `add_account` écrit `config_sync = true` pour ce compte. L'écran d'ajout ne propose pas de la désactiver ; il dit que la boîte est synchronisée et par quels auteurs. L'utilisateur avancé peut la désactiver en modifiant `accounts.toml` (section « Désactivation »).
- `test_account` lit déjà le stock et les updates, sans rien écrire : les rôles de dossiers reçus préremplissent les choix de l'écran « Sur le serveur » (`ui.md`).
- `add_account` applique la configuration lue **avant** toute autre étape : création des dossiers manquants, rôles, décisions des correspondants, archivage initial et premier screening. Ainsi un nouveau Mac ne crée pas de dossiers du workflow en double, et ne met pas en Quarantine des expéditeurs déjà décidés.
- Un rôle laissé tel que l'écran le montrait (rôle reçu, ou proposition du noyau) est un choix du noyau, daté 0, jamais publié : un rôle reçu l'emporte sur lui. Seul un rôle que l'utilisateur a changé dans l'écran est daté et publié. L'app envoie tous les rôles, changés ou non : sans cette règle, chaque nouveau Mac republierait tous ses rôles et l'emporterait sur ceux des autres. La même règle vaut pour un compte ajouté sans synchronisation.
- La lecture faite par `add_account` est enregistrée (`config_sync_state`) : le worker ne relit pas les mêmes messages et n'écrit pas de premier stock, puisque la boîte en a un.

**Le dossier n'existe pas** : la synchronisation est désactivée par défaut. L'écran « Sur le serveur » la propose, avec le choix des dossiers du workflow. Si l'utilisateur l'active, la section « Activation » s'applique à la fin d'`add_account`.

Dans les deux cas, l'écran demande le **nom d'auteur** (`config_sync_author`), obligatoire. Il est prérempli avec le nom court de l'utilisateur macOS (`whoami`). C'est le nom que les collègues verront dans leur historique ; on le choisit entre personnes qui partagent la boîte. Un utilisateur qui a plusieurs Mac peut leur donner le même nom : ils sont alors un seul auteur.

### Activation

Sur un compte existant (`update_account` avec `config_sync`, `nicemailer account set <clé> --share`, ou `accounts.toml` modifié à la main), ou à l'ajout d'un compte dont la boîte n'est pas encore synchronisée. Le fichier modifié relance le worker du compte, qui fait :

1. Création du dossier `nicemailer-sync` s'il n'existe pas.
2. Lecture (section « Lecture »).
3. Compaction (section « Compaction ») qui intègre en plus toutes les entrées locales de l'utilisateur et les acceptations automatiques qui passent le filtre de confidentialité (section 6) et sont plus récentes que celles du serveur. La première écriture d'une boîte est donc toujours un stock, quel que soit le nombre de décisions.

### Lecture

Toutes les `config_sync.poll_interval_secs` (120 s par défaut), le moteur contrôle le dossier par `STATUS` (`UIDVALIDITY`, `UIDNEXT`, `MESSAGES`, et `HIGHESTMODSEQ` si CONDSTORE est disponible). S'il n'a pas changé depuis la dernière lecture, rien n'est fait : le décompte des updates et la date du plus ancien, appris à la lecture précédente, sont gardés avec le `STATUS` (`config_sync_state.status`), et suffisent à décider d'une compaction. Un `STATUS` refusé (`NO`) sur un compte déjà lu signifie que le dossier a été supprimé (section « Désactivation »).

Sinon :

1. `UID FETCH 1:* (UID INTERNALDATE BODY.PEEK[HEADER.FIELDS (SUBJECT X-NICEMAILER-CONFIG)])` : le dossier est petit. Le moteur ne s'appuie pas sur `SEARCH HEADER`, dont la prise en charge varie selon les serveurs.
2. Il télécharge les messages dont l'UID n'a pas encore été appliqué : stocks et updates. Il mémorise par compte l'ensemble des UID appliqués, réduit aux UID encore présents. Un `UIDVALIDITY` changé vide cet ensemble : tout est relu, ce qui est sans risque (section 5).
3. Il fusionne leurs entrées (section 5), après les contrôles de la section 9, et applique le résultat en base dans une transaction :
   - une entrée d'un auteur refusé est ignorée (section 8) ;
   - une entrée `_by = 'core'` est ignorée (elle n'aurait pas dû être publiée) ;
   - une entrée distante qui l'emporte sur l'entrée locale la remplace ; une adresse ou un domaine inconnu est créé ;
   - le rôle d'un dossier n'est appliqué que si ce chemin existe dans la liste des dossiers du compte ; sinon il est réessayé après la prochaine synchronisation de la liste ;
   - un auteur jamais vu sur ce compte est enregistré et signalé (section 8) ;
   - un titre de conversation est appliqué à la conversation que désigne sa clé, ou mis en attente (section « Titres de conversation ») ;
   - un `AccountChanged` est émis pour le compte si ses rôles ou ses tags ont changé.

Une décision de screening reçue ne déclenche pas le rangement des anciens mails de l'expéditeur (`dossiers.md`, « Décision sur un expéditeur ») : le Mac qui a pris la décision les a déjà rangés sur le serveur, et la synchronisation IMAP rapporte ces déplacements. Sur une adresse vue uniquement localement, les mails restent où ils sont.

L'application d'entrées reçues ne déclenche aucune écriture : seules les modifications locales en déclenchent. Deux Mac ne se renvoient donc pas les mêmes entrées.

### Écriture des updates

Une modification locale d'un élément synchronisé (décision, `auth_policy`, provenance forcée, rôle, tag, groupe, appartenance, titre de conversation) par une source autre que `core`, ou une acceptation automatique, est inscrite, dans la même transaction, dans la file de publication de chaque compte synchronisé dont elle passe le filtre de confidentialité (section 6). Ce sont des **triggers SQLite** qui l'inscrivent (`schema.sql`, `config_sync_*`), et non chaque fonction qui écrit : un point d'écriture ajouté plus tard publie sans qu'on y pense. Ils ignorent la source `config_sync`, et la source `core` sauf pour une acceptation automatique (date `0`), inscrite comme `correspondent`. Deux triggers notent les adresses de chaque mail reçu dans `config_sync_seen`, et un troisième inscrit ce qui était déjà décidé sur une adresse à sa première apparition (section 6). Une première décision annulée (date NULL) part comme une pierre tombale datée de l'annulation : sans elle, les autres Mac garderaient la décision.

L'envoi est regroupé : il part `config_sync.push_delay_secs` (60 s) après la dernière modification, et au plus tard `config_sync.push_max_delay_secs` (300 s) après la première. Un tri de Quarantine en série produit ainsi un message, et un long tri ne retient pas tout jusqu'à la fin. La file est aussi envoyée sans attendre à l'arrêt du noyau, en 5 s au plus : un serveur lent ne retarde pas l'arrêt, et ce qui n'est pas parti part au démarrage suivant. `sync_now` (`nicemailer sync now`) lit le dossier et envoie la file tout de suite, sans tenir compte des délais.

Les autres Mac ne lisent qu'à leur interrogation suivante : le délai moyen avant qu'ils voient une décision est d'environ `push_delay_secs` + `poll_interval_secs` / 2, soit 2 min avec les valeurs par défaut. Envoyer plus tôt ne ferait presque rien gagner.

L'envoi part de la file de publication elle-même, et non d'une action du spool : la file est déjà une file d'attente persistante, une par compte, qui garde chaque modification jusqu'à son envoi ; une action `push_config` en plus serait une seconde file à tenir en accord avec la première. L'envoi tourne sur la connexion de travail du compte, entre deux passes de synchronisation des mails : le réveil pour la configuration ne lance pas de passe. Son contenu est calculé **au moment de l'envoi** :

1. Lire la file de publication du compte ; prendre la valeur **actuelle** de chaque entrée en base (une entrée modifiée trois fois part une fois).
2. Découper en messages de 100 entrées au plus.
3. `APPEND` de chaque update (flag `\Seen`), puis contrôle de l'`INTERNALDATE` (section 5, « Mac en avance »).
4. Retirer de la file les entrées envoyées qui n'ont pas été modifiées depuis l'étape 1.

### Compaction

Après une lecture, un Mac lance la compaction si le dossier contient plus de `config_sync.compact_max_updates` (200) updates, ou si le plus ancien a plus de `config_sync.compact_max_age_days` (14) jours. Il attend d'abord un délai aléatoire de 0 à 60 s, puis revérifie : deux Mac compactent rarement en même temps.

1. Lire tous les stocks et tous les updates lisibles, en notant leurs UID.
2. Les fusionner (section 5), sans appliquer les choix propres au Mac : les entrées des auteurs refusés restent dans le stock, qui est commun à tous.
3. `APPEND` du nouveau stock (objet `<horodatage>_stock_<auteur>`).
4. `UID STORE +FLAGS (\Deleted)` puis `UID EXPUNGE` des **seuls UID lus à l'étape 1**, ainsi que des messages rejetés pour date future. Un serveur sans UIDPLUS reçoit un `EXPUNGE` simple. Sur Gmail, où `EXPUNGE` ne fait que retirer le libellé, les messages sont déplacés dans `[Gmail]/Trash`.

Si deux Mac compactent en même temps, chacun ne supprime que ce qu'il a lu : il reste deux stocks, que la lecture suivante fusionne et que la compaction suivante remplace par un seul. Un update déposé pendant la compaction n'est pas lu, donc pas supprimé : il reste en update. Aucune modification n'est perdue.

Un Mac qui n'avait pas encore lu les updates compactés les retrouve dans le nouveau stock.

Un Mac dont le format est plus ancien que l'un des messages présents ne compacte pas (section 9).

### Titres de conversation

Le titre qu'un utilisateur donne à une conversation (`ctrl-r`, `ui.md`) est synchronisé comme un tag : il est propre à la boîte, et tous ceux qui la partagent le voient. « Privé » veut dire qu'il n'est jamais écrit dans un mail ni envoyé à un correspondant, pas qu'il est caché aux autres utilisateurs de la boîte. Le panneau `ctrl-r` le rappelle quand le compte est synchronisé et que d'autres auteurs y écrivent : « visible par les autres utilisateurs de la boîte ».

**Clé.** `thread.id` diffère d'un Mac à l'autre, et une conversation n'est que le résultat du threading sur les mails présents localement, qui peuvent différer (import mbox sur un seul Mac, dossier pas encore synchronisé, mail supprimé). La clé d'un titre est donc le `Message-ID` d'un mail de la conversation :

- elle est choisie au premier titre : le `Message-ID` du premier mail de la conversation (celui qui porte la ligne `rename_thread` d'`audit_log`), ou du suivant si celui-ci n'en a pas ;
- elle est **mémorisée** sur la conversation (`thread.custom_subject_key`) et n'est plus recalculée : un mail plus ancien arrivé ensuite change le premier mail, pas la clé. Un titre modifié ou retiré garde la même clé, ce qui fait fonctionner la pierre tombale ;
- une conversation dont aucun mail n'a de `Message-ID` garde son titre localement, sans le publier.

**Retrouver la conversation.** À la réception d'un titre de clé `K`, le noyau cherche dans le compte :

1. le mail dont le `Message-ID` est `K` (index `idx_message_msgid`) ;
2. à défaut, un mail qui cite `K` dans `References` (`idx_message_reference_ref`) : c'est le parent fantôme du threading, qui retrouve la conversation même si le mail qui sert de clé a été supprimé ;
3. à défaut, l'entrée est **mise en attente** (`config_sync_pending`) : elle est réessayée après chaque synchronisation des mails du compte et à chaque lecture du dossier, sur une table presque toujours vide. Une entrée plus récente de même clé remplace celle qui attend, jamais une plus ancienne. L'insertion d'un message, chemin le plus chargé du noyau, n'est pas alourdie : le titre attend au plus la fin du lot de mails en cours.

Le titre reçu est contrôlé comme une saisie locale (`nm_api::thread_title` : 200 caractères au plus, une ligne), sa copie de recherche `custom_subject_norm` est recalculée, la conversation prend la clé reçue, et la conversation et ses dossiers sont annoncés. Le journal est inscrit sur le premier mail de la conversation, comme en local (`rename_thread`, `created_by = 'config_sync'`, avec l'auteur).

**Fusion de deux conversations titrées.** Deux conversations qui fusionnent, localement ou parce que deux titres reçus désignent la même conversation, gardent **le titre le plus récent** (`thread.date_custom_subject_modified`, puis le départage de la section 5), avec sa clé. Cette règle remplace « celui de la plus ancienne » : elle donne le même résultat sur tous les Mac, quel que soit l'ordre d'arrivée des mails. L'autre clé ne désigne plus aucune conversation ; son entrée reste dans le stock sans effet. Une conversation qui se scinde (mail supprimé) laisse le titre à la partie qui contient la clé ou la cite.

**Inchangé.** L'agent MCP ne peut toujours pas donner de titre : aucune entrée `by = 'mcp'`. `z` annule un titre comme une modification locale, publiée comme les autres. Les entrées dont la conversation a disparu de tous les Mac restent dans le stock : moins de 300 octets chacune, pour quelques dizaines de conversations titrées.

### Désactivation

- **Par `accounts.toml`** (`config_sync = false`, écrit aussi par `update_account` et `nicemailer account set <clé> --no-share`) : le Mac cesse de lire et d'écrire. `config_sync_author` reste dans le fichier, pour une activation ultérieure. Le dossier et ses messages restent sur le serveur pour les autres Mac.
- **Suppression du dossier** (par exemple depuis un webmail) : un Mac qui ne trouve plus le dossier cesse de lire et d'écrire pour ce compte, sans le recréer, et le signale dans les réglages du compte. C'est le moyen d'arrêter la synchronisation pour tous. Seule une nouvelle activation recrée le dossier.

## 8. Auteurs

Chaque Mac garde, par compte, la liste des auteurs vus dans les messages de synchronisation.

- **Nouvel auteur.** Un auteur jamais vu sur ce compte (hors son propre nom) déclenche une alerte : « Nouvel auteur dans la synchronisation de <compte> : <nom> ». Les auteurs présents à l'ajout du compte sont montrés dans l'écran d'ajout et ne déclenchent pas d'alerte.
- **Refuser un auteur.** Dans les réglages du compte, l'utilisateur peut refuser les modifications d'un auteur. Ce Mac ignore alors ses entrées, à partir des prochaines lectures. Les décisions déjà appliquées restent en place ; une action distincte, « Annuler ses décisions », rétablit pour chaque entrée la valeur d'avant la dernière modification de cet auteur, lue dans `audit_log`, si l'entrée n'a pas été modifiée depuis. Ces rétablissements sont des modifications locales, publiées comme les autres.
- **Accepter à nouveau** un auteur relit tout le dossier (l'ensemble des UID appliqués est vidé) : ses entrées présentes dans le stock et les updates s'appliquent alors.
- **Historique.** Une modification reçue est journalisée dans `audit_log` avec `created_by = 'config_sync'`, l'auteur dans la colonne `author`, et dans `detail.sync` l'entrée au format des messages : compte, section, clé, attribut, date, source distante (`by`), valeur d'avant et d'après. « Annuler ses décisions » relit ces lignes. L'écran Historique peut n'afficher que les modifications reçues par la synchronisation, et celles d'un auteur donné (`tracabilite.md`).

L'auteur est déclaratif : rien n'empêche un Mac d'écrire sous un autre nom. Refuser un auteur protège des erreurs d'un collègue, pas d'un accès malveillant à la boîte (section 1, « Ce qui reste hors périmètre »).

## 9. Robustesse et validation

À la réception, chaque entrée passe les **mêmes contrôles qu'une modification locale** : valeur dans l'énumération (`inbox`, `newsletter`, `paperwork`, `banned` pour le screening, jamais `quarantine`), adresse et domaine valides, pas de règle sur un domaine public (`domaines-publics.md`, sous-domaines compris), couleur et nom de tag valides. Une entrée refusée est ignorée et journalisée ; les autres entrées du message s'appliquent. Pour une adresse ou un domaine, seul l'attribut fautif est écarté.

Les contrôles se font **message par message, avant la fusion** : une entrée datée dans le futur qui gagnerait la fusion effacerait sinon une entrée valide. Ils sont de deux niveaux :

- **Format** : entrée mal formée, datée dans le futur, datée `0` ou faite par `core`. Aucun Mac ne l'applique, et la compaction ne la reporte pas dans le stock.
- **Règles du Mac** : règle sur un domaine public. Le Mac ne l'applique pas, mais la compaction la garde : la liste des domaines publics change d'une version de l'app à l'autre, et le stock est commun à toutes.

- **Message illisible** (objet hors modèle, JSON invalide, pièce jointe absente, taille dépassée) : ignoré et journalisé. Il n'est jamais supprimé.
- **Date dans le futur** : section 5.
- **Format plus récent que celui que le noyau comprend** (`X-NiceMailer-Config` supérieur) : le noyau applique les sections qu'il connaît. Il peut encore déposer des updates, qui n'effacent rien, mais il **ne compacte plus** tant qu'il n'est pas mis à jour : un stock écrit par lui perdrait les données qu'il ne sait pas lire. L'app le signale dans les réglages du compte.
- **Champs inconnus** dans un format connu : conservés par la compaction (section 4).
- **Messages supprimés par un autre client** : les entrées déjà appliquées restent en base ; les Mac continuent à déposer leurs updates. Un stock perdu n'est pas reconstruit.

## 10. Screening sur plusieurs Mac

Plusieurs Mac peuvent trier la même Inbox en même temps.

- **Déplacements concurrents.** Deux Mac voient le même mail et lancent chacun un `UID MOVE`. Le second constate que le message a disparu du dossier source : c'est traité comme un **succès**, pas comme un échec à annuler (`modele de donnees.md`, section 6, « Message disparu du serveur »).
- **Règle pas encore reçue.** Si un Mac n'a pas encore lu une décision prise sur un autre, un mail de cet expéditeur peut aller en Quarantine pendant ce délai (2 min en moyenne). Ce n'est pas corrigé : c'est la limite du best effort.

## 11. Données

```sql
-- account : l'activation et le nom d'auteur sont les clés config_sync et
-- config_sync_author du compte dans accounts.toml, pas des colonnes
-- (configuration.md). En base, le moteur crée la ligne config_sync_state
-- d'un compte à l'activation et la supprime à la désactivation : elle
-- marque les comptes synchronisés pour les triggers.

-- folder : rôle 'config' (dossier nicemailer-sync) ;
date_role_modified INTEGER,          -- horodatage de l'attribution du rôle ; 0 = rôle proposé

-- address : date_screening_modified existe déjà ; target NULL avec une date =
-- décision retirée ; date 0 = décision du noyau (perd toujours, publiée
-- comme correspondent, section 5).
-- date_auth_policy_modified et date_sender_kind_modified existent déjà.

-- tag : date_modified (colonne commune de traçabilité) sert d'horodatage d'entrée
date_deleted INTEGER,                -- pierre tombale : tag supprimé, masqué partout

-- contact_group : sync_key (clé d'entrée), date_modified comme horodatage,
-- date_deleted (pierre tombale) ; contact_group_member : date_modified,
-- date_removed (pierre tombale). Voir groupes.md.

-- thread : clé, date et source du titre (custom_subject existe depuis la version 20)
custom_subject_key           TEXT,     -- Message-ID qui identifie la conversation entre Mac
date_custom_subject_modified INTEGER,  -- titre donné ou retiré ; avec custom_subject NULL = pierre tombale
custom_subject_by            TEXT,     -- source du titre (thread n'a pas de modified_by)
CREATE INDEX idx_thread_custom_subject_key ON thread (account_id, custom_subject_key)
    WHERE custom_subject_key IS NOT NULL;

-- pending_action : kind 'push_config' prévu à l'origine, inutilisé (section 7,
-- « Écriture des updates ») ; laissé dans la contrainte pour ne pas
-- reconstruire la table.

-- audit_log : auteur d'une modification reçue par la synchronisation
author TEXT,                         -- NULL = modification faite sur ce Mac

-- État de lecture par compte ; sa présence active la synchronisation du compte.
CREATE TABLE config_sync_state (
    account_id  INTEGER PRIMARY KEY REFERENCES account(id) ON DELETE CASCADE,
    uidvalidity INTEGER,
    applied     TEXT NOT NULL DEFAULT '[]', -- JSON : UID appliqués, encore présents
    status      TEXT,                -- JSON : dernier STATUS vu (UIDNEXT, MESSAGES, HIGHESTMODSEQ)
    problem     TEXT                 -- folder_gone, clock_ahead, format_newer, stock_too_big
) STRICT;

-- File de publication : entrées modifiées localement, à publier par compte,
-- remplie par les triggers config_sync_*.
CREATE TABLE config_sync_outbox (
    account_id    INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    section       TEXT NOT NULL,     -- addresses, domains, folder_roles, tags, groups, group_members, thread_titles
    entry_key     TEXT NOT NULL,     -- adresse, domaine, rôle, mot-clé, sync_key, "sync_key adresse" ou Message-ID
    attribute     TEXT NOT NULL,     -- screening, auth_policy, sender_kind, correspondent ; '' pour une entrée en bloc
    date_modified INTEGER NOT NULL,  -- pour l'étape 4 de l'écriture
    modified_by   TEXT NOT NULL,     -- source de la modification : address.modified_by est commun à plusieurs attributs
    PRIMARY KEY (account_id, section, entry_key, attribute)
) STRICT, WITHOUT ROWID;

-- Adresses vues dans chaque boîte synchronisée (section 6), et domaines dont
-- la règle y a été publiée (version 32).
CREATE TABLE config_sync_seen (
    account_id    INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    entity        TEXT NOT NULL CHECK (entity IN ('address','domain')),
    entity_id     INTEGER NOT NULL,
    at_activation INTEGER NOT NULL DEFAULT 0 CHECK (at_activation IN (0,1)),
    PRIMARY KEY (account_id, entity, entity_id)
) STRICT, WITHOUT ROWID;

-- Entrées reçues qui attendent leur conversation (titre), leur dossier
-- (rôle) ou leur groupe (appartenance).
CREATE TABLE config_sync_pending (
    account_id  INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    section     TEXT NOT NULL,
    entry_key   TEXT NOT NULL,
    entry       TEXT NOT NULL,       -- JSON : l'entrée reçue (value, at, by, author)
    PRIMARY KEY (account_id, section, entry_key)
) STRICT, WITHOUT ROWID;

-- Auteurs vus, par compte.
CREATE TABLE sync_author (
    account_id       INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    name             TEXT NOT NULL,
    date_first_seen  INTEGER NOT NULL,
    date_refused     INTEGER,         -- NULL = accepté
    PRIMARY KEY (account_id, name)
) STRICT, WITHOUT ROWID;
```

Une modification reçue par la synchronisation est enregistrée avec `modified_by = 'config_sync'` (ou `created_by` pour une entrée créée), et les dates prennent l'horodatage de l'entrée reçue, pas l'heure locale : sinon, la fusion suivante considérerait à tort la copie locale comme plus récente. Elle est aussi inscrite dans `audit_log`, avec son auteur (`tracabilite.md`).

## 12. Paramètres

Ces paramètres sont des clés de `config.toml` ; le catalogue complet est dans `configuration.md`, section 11.

| Paramètre | Rôle | Valeur initiale |
| --- | --- | --- |
| `config_sync.poll_interval_secs` | Intervalle de lecture du dossier `nicemailer-sync` | 120 |
| `config_sync.push_delay_secs` | Envoi d'un update après ce délai sans nouvelle modification locale | 60 |
| `config_sync.push_max_delay_secs` | Délai maximal entre la première modification en attente et l'envoi | 300 |
| `config_sync.compact_max_updates` | Nombre d'updates au-delà duquel un Mac compacte | 200 |
| `config_sync.compact_max_age_days` | Âge du plus ancien update au-delà duquel un Mac compacte | 14 |

Clés du compte dans `accounts.toml` : `config_sync` (booléen, faux par défaut sauf boîte déjà synchronisée) et `config_sync_author` (nom d'auteur, obligatoire quand `config_sync` est vrai).

La tolérance sur les dates futures (300 s, section 5) et les tailles maximales (100 entrées et 64 Ko par update, 8 Mo par stock) sont des constantes du format, pas des réglages : tous les Mac doivent appliquer les mêmes.

## 13. Tests exigés

- Fusion : entrée la plus récente retenue ; égalité départagée de façon identique quel que soit l'ordre des messages, y compris pour les entrées en bloc (tags, groupes).
- Une décision du noyau perd contre une décision de l'utilisateur reçue, même plus ancienne.
- Acceptation automatique : publiée comme `correspondent` ; appliquée à une adresse sans décision, jamais à une adresse décidée ni à une pierre tombale ; pas republiée par le Mac qui la reçoit ; confirmée par l'utilisateur, publiée comme une décision ; acceptation due à un compte d'archives présente sur l'autre Mac.
- Première apparition d'une adresse : ce qui avait été décidé avant part avec le premier mail, une seule fois, à la date de la décision ; une décision reçue d'un autre Mac ne part pas ; la règle d'un domaine n'est pas republiée à chaque nouvelle adresse.
- Pierre tombale : une décision retirée sur un Mac ne revient pas depuis un autre.
- Date locale `max(maintenant, date_existante + 1)` : une modification faite après réception d'une entrée datée en avance l'emporte.
- Date future : un message ou une entrée qui dépasse l'`INTERNALDATE` de plus de 300 s est rejeté ; une entrée ancienne est acceptée.
- Mac en avance : son update rejeté est supprimé, ses entrées restent à publier et partent quand l'heure du serveur les rattrape.
- Validation : valeur hors énumération, domaine public, adresse invalide rejetés entrée par entrée et journalisés.
- Filtre : une décision sur une adresse jamais vue dans la boîte n'est pas publiée ; un domaine sans adresse vue, ni de ses sous-domaines, non plus ; un groupe sans membre vu non plus.
- Pas de republication : une décision reçue par la boîte A n'est pas publiée dans la boîte B.
- Regroupement : une série de décisions donne un seul update après 60 s de calme ; un tri continu envoie au plus tard après 300 s ; découpage au-delà de 100 entrées ; envoi à l'arrêt du noyau.
- Compaction : stock produit, updates lus supprimés, update déposé pendant la compaction conservé ; deux compactions simultanées laissent deux stocks, fusionnés à la lecture puis réduits à un seul.
- Un Mac qui n'avait pas lu des updates compactés retrouve leurs entrées dans le stock.
- Stock : les auteurs et dates de chaque entrée sont conservés ; les entrées d'un auteur refusé y restent.
- Ajout d'un compte dont la boîte est synchronisée : synchronisation activée, configuration appliquée avant la création des dossiers, les décisions des correspondants et le premier screening.
- Activation : la première écriture est un stock qui contient les entrées locales filtrées.
- Auteurs : alerte pour un nouvel auteur ; entrées d'un auteur refusé ignorées ; « Annuler ses décisions » rétablit les valeurs précédentes non modifiées depuis ; accepter à nouveau relit tout.
- Historique : une modification reçue porte `created_by = 'config_sync'` et son auteur ; filtre par auteur.
- Entrée distante sur une adresse inconnue : adresse créée avec sa décision.
- Rôle reçu pour un dossier absent localement : appliqué après la synchronisation de la liste des dossiers.
- Titres : titre donné sur un Mac présent sur l'autre ; titre retiré qui ne revient pas ; titre reçu avant le mail, mis en attente puis appliqué à son arrivée ; mail clé supprimé mais conversation retrouvée par `References` ; clé inchangée quand un mail plus ancien arrive ; conversation sans `Message-ID` jamais publiée ; deux conversations titrées sur deux Mac qui fusionnent gardent le titre le plus récent, le même sur les deux Mac ; titre reçu trop long ou sur plusieurs lignes rejeté ; titre jamais présent dans un mail envoyé.
- Message illisible : ignoré, jamais supprimé.
- Format plus récent : lecture des sections connues, updates possibles, aucune compaction.
- `UIDVALIDITY` changé : tout est relu, sans effet en double.
- Dossier supprimé sur le serveur : plus de lecture ni d'écriture, pas de recréation, problème signalé.
- Application d'entrées reçues : aucune écriture déclenchée.
- Dossier `nicemailer-sync` : absent des listes, de la recherche et du screening.
- Déplacement concurrent de deux Mac : le second `move` passe à `done`, aucune annulation locale.

## 14. Contrat

| Méthode | Rôle | Réservée aux personnes |
| --- | --- | --- |
| `config_sync_status(account?)` | Pour chaque compte qui partage ses réglages : nom d'auteur, dossier, lu ou non, problème, modifications en attente d'envoi ou de leur cible, auteurs vus | non |
| `set_sync_author_refused(account, author, refused)` | Refuser un auteur (section 8), ou l'accepter de nouveau, ce qui relit tout le dossier aussitôt | oui |
| `revert_sync_author(account, author)` | « Annuler ses décisions » (section 8) | oui |
| `config_sync_verify(account)` | Compare le dossier du serveur, lu, vérifié et fusionné comme à la réception, avec la base, dans les deux sens ; chaque écart a sa raison | non |
| `sync_now(account?)` | Lit le dossier et envoie la file sans attendre les délais, avec une passe des mails | non |

`list_history` et `list_history_groups` acceptent `authors` (`tracabilite.md`). Les événements `ConfigSyncChanged` et `ConfigSyncNewAuthor` sont décrits dans `evenements.md`. Aucune de ces méthodes n'est ouverte à l'agent MCP. Le CLI les expose sous `nicemailer config-sync status | refuse | accept | revert | push | verify`.
