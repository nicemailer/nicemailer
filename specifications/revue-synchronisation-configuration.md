# Revue critique : `synchronisation-configuration.md`

Date : 2026-12-04. Objet : remarques sur la spec avant implémentation.

État constaté dans le code : la synchronisation n'est pas encore codée. Seuls le schéma (rôle de dossier `config`, action `push_config`) et les colonnes d'horodatage existent. La spec peut donc encore changer sans migration ni compatibilité à préserver.

## Suite donnée (2026-12-05)

La spec a été révisée : journal d'updates et stock unique compacté, nom d'auteur par Mac, décisions du noyau datées 0 et non publiées, dates futures rejetées par rapport à l'`INTERNALDATE`, dates locales `max(maintenant, date_existante + 1)`, validation à la réception, pas de republication d'une boîte à l'autre, activation d'office si la boîte est déjà synchronisée, regroupement des envois (60 s, 300 s au plus), lecture toutes les 120 s.

Écartés par décision : l'authentification des auteurs (environnement de confiance) ; la désactivation dans l'interface quand la boîte est déjà synchronisée (elle reste possible dans `accounts.toml`) ; le rangement des mails restés en Quarantine à la réception d'une décision (3.1) ; la compression de la pièce jointe (3.2).

## Appréciation générale

Le choix de base tient : un document par boîte sur le serveur IMAP, chaque entrée datée, la plus récente l'emporte, avec des pierres tombales et une écriture qui passe par le spool. C'est simple et ne dépend d'aucun service tiers.

Les problèmes sérieux ne sont pas dans cette architecture. Ils portent sur trois points : les horodatages, ce qui déclenche une écriture, et la confiance accordée aux données qui viennent d'une boîte partagée.

## 1. Points graves

### 1.1 Les décisions automatiques écrasent les décisions de l'utilisateur

Le noyau prend des décisions de lui-même : `inbox` pour les correspondants, à l'import (`import-initial.md`, section 4) puis au fil de l'eau (« écrire à quelqu'un vaut décision Inbox », `dossiers.md`). Ces décisions sont datées du moment où elles sont créées, et la fusion les traite comme n'importe quelle autre entrée.

Scénario :

1. Sur le Mac A, l'utilisateur classe `x@example.com` en `newsletter` à T.
2. Le Mac B n'a pas encore lu cette décision. L'utilisateur y répond à `x@example.com` à T+30 : le noyau crée `inbox`, datée de T+30.
3. À la fusion, `inbox` l'emporte. Le choix explicite de l'utilisateur est perdu.

Cas pire : sur un nouveau Mac, l'import initial passe avant la première lecture de la configuration. Il crée des centaines de décisions `inbox` datées de l'instant, et chacune l'emporte sur la décision plus ancienne lue sur le serveur.

Propositions :

- Une décision `created_by = 'core'` doit être plus faible qu'une décision de l'utilisateur. Deux façons de le faire : soit elle reçoit l'horodatage 0, soit chaque entrée porte un niveau de priorité qui est comparé avant la date.
- Imposer l'ordre au démarrage d'un compte synchronisé : la configuration est lue avant l'import initial et avant le premier screening.

### 1.2 Une horloge en avance fait perdre des modifications locales

Le §5 dit qu'un Mac dont l'horloge avance « l'emporte à tort pendant l'écart ». En réalité, l'effet est pire :

1. Le Mac A avance de 10 minutes. Il écrit une entrée datée T+600.
2. Le Mac B l'applique et garde la date reçue, T+600 (règle du §10).
3. À T+60, l'utilisateur de B modifie la même entrée. Elle est datée T+60, donc « plus ancienne » que sa propre copie locale.
4. Cette modification n'est jamais publiée. Une prochaine lecture peut même rétablir l'ancienne valeur sur B.

NTP ne protège pas d'une horloge réglée à la main, d'une VM ou d'un Mac resté longtemps hors ligne.

Proposition : une modification locale prend la date `max(maintenant, date_existante + 1)`. C'est une horloge hybride réduite au minimum. Elle garantit qu'une action locale l'emporte toujours sur ce que le Mac connaissait avant, quelle que soit l'heure des autres Mac.

### 1.3 Une boîte partagée contrôle les règles globales sans validation

Les décisions sont globales (§2) : ce qu'un collègue décide sur une boîte partagée s'applique aussi aux boîtes personnelles. La spec l'assume, mais elle ne valide pas ce qu'elle reçoit. Toute personne qui a accès à la boîte, ou un compte compromis, peut déposer un document qui :

- porte un horodatage très loin dans le futur (`9999999999`). L'entrée l'emporte alors pour toujours, et plus personne ne peut la modifier ;
- est énorme (centaines de Mo, millions d'adresses) et bloque tous les Mac ;
- contient une valeur interdite (`"quarantine"`, une chaîne inconnue) ;
- contient une règle sur un domaine public (`gmail.com` en `banned`). `domaines-publics.md` interdit ces règles à la création, mais la spec ne dit pas que la réception passe par le même contrôle.

Propositions :

- Plafonner les dates reçues à « maintenant + marge » (par exemple 1 jour).
- Fixer une taille maximale de document et un nombre maximal d'entrées.
- Rejeter les valeurs hors de l'enum, entrée par entrée, en journalisant le rejet.
- Appliquer à la réception les mêmes contrôles qu'à la création locale (domaines publics, adresses valides).
- Se poser franchement la question : une boîte partagée doit-elle pouvoir *bannir* une adresse dans mes boîtes personnelles ? Une option serait de n'importer d'une boîte partagée que les décisions sur des adresses que je n'ai jamais tranchées moi-même.

### 1.4 Avec Gmail, `\Deleted` + `EXPUNGE` ne supprime rien

Avec le réglage par défaut de Gmail, supprimer un message d'un libellé ne fait que retirer ce libellé : le message reste dans `[Gmail]/All Mail`. Chaque écriture (§7, étape 4) laisserait donc une copie d'environ 1,3 Mo (base64 compris) qui s'accumule. Cela consomme le quota et pollue la recherche dans le webmail Gmail.

Gmail est une cible de la V1 (`plan-imap.md`, section 6). La spec doit traiter ce cas, par exemple en déplaçant le message vers `[Gmail]/Trash` puis en le supprimant, ou au moins le documenter comme une limite.

## 2. Incohérences et trous

### 2.1 Ce qui déclenche une écriture est contradictoire

Le §7 donne deux règles qui ne disent pas la même chose :

- « Une écriture est nécessaire quand une entrée locale (après filtre de confidentialité) est plus récente que celle du serveur, ou quand le dossier contient plusieurs messages. »
- « L'application d'entrées reçues ne déclenche pas d'écriture : seules les modifications locales en déclenchent. »

Conséquences :

- Le §6 annonce qu'une décision reçue d'une boîte partagée « n'est republiée vers mes autres boîtes synchronisées que si l'adresse y a été vue ». Mais aucune règle ne déclenche cette écriture : elle n'arrive que par hasard, à la prochaine modification locale sur ce compte.
- Même trou quand une adresse apparaît pour la première fois dans une boîte. La décision qui existait déjà ne passe le filtre de confidentialité qu'à partir de ce moment, et rien ne la publie.
- Le cas « plusieurs messages dans le dossier » doit être résolu par une écriture déclenchée à la lecture, ce qui contredit la seconde règle.

Proposition : le déclencheur est l'écart entre ce qui est sur le serveur et les entrées locales filtrées. Cet écart est évalué après une modification locale, après une lecture et après l'ingestion d'une adresse nouvelle pour le compte. Le ping-pong entre Mac est évité par le critère « strictement plus récent », pas par l'origine de la modification. Il faut aussi écrire explicitement que `push_config` ne fait aucun `APPEND` si, à l'exécution, rien n'est plus récent que le serveur.

### 2.2 Ce qui est synchronisé ne correspond pas au format

- Le §3 synchronise la provenance forcée (`sender_kind_user`), mais le format JSON du §4 n'a aucun champ pour elle.
- Le §10 ne mentionne pas `date_sender_kind_modified`, qui existe pourtant dans `schema.sql`.

### 2.3 Le départage à date égale n'est pas défini pour les entrées à plusieurs champs

« La plus grande valeur dans l'ordre lexicographique » est défini pour une chaîne. Ce n'est pas le cas pour un tag `{name, color}`, un groupe `{name, color, position}` ou un rôle `{path}`. Sans sérialisation canonique, ou sans comparaison champ par champ dans un ordre fixé, l'affirmation « même résultat quel que soit l'ordre de fusion » n'est pas garantie.

### 2.4 Les conventions d'horodatage ne sont pas uniformes

- Les adresses ont un horodatage par attribut (`screening_at`, `auth_policy_at`).
- Les tags, groupes, appartenances et rôles ont un seul `at` pour toute l'entrée.

Le §8 promet de conserver les champs inconnus. Mais si un Mac ancien réécrit une entrée de tag plus récente, rien ne dit ce que deviennent les champs ajoutés par un format futur. Il faut une règle générale, fixée avant la version 1 parce qu'on ne pourra plus la changer ensuite. Par exemple : tout champ `foo` va avec `foo_at`, ou bien tout un objet partage un même `at` et est remplacé en bloc, champs inconnus compris.

### 2.5 La version du format apparaît deux fois

Elle figure dans l'en-tête `X-NiceMailer-Config` et dans le champ `"format"` du JSON. Le §8 se fonde sur l'en-tête. Il faut n'en garder qu'une, ou dire laquelle fait foi si elles diffèrent.

### 2.6 Rôles de dossiers

- Il n'existe pas de pierre tombale pour retirer un rôle (par exemple `"path": null`).
- Un dossier renommé ou supprimé par un autre client laisse un rôle qui ne pointe sur rien. Il est « réessayé après la prochaine synchronisation de la liste », indéfiniment.
- Rien n'est dit si le rôle reçu vise un dossier qui a déjà un autre rôle localement.
- Les dossiers du workflow créés par NiceMailer ont des noms localisés. Si le Mac A, en français, crée « À faire » et que le Mac B, en anglais, crée « Todo » avant d'avoir lu la configuration, la fusion n'en garde qu'un et l'autre reste orphelin, avec ses mails. Il faut lire la configuration avant de créer les dossiers du workflow.

### 2.7 Les clés ne sont pas normalisées

Rien ne dit comment écrire les adresses (casse de la partie locale et du domaine) ni les domaines internationalisés (punycode ou Unicode). Deux Mac qui normalisent différemment créeraient deux entrées pour la même adresse, et la fusion ne les départagerait jamais.

### 2.8 Domaines et sous-domaines

Une règle sur `example.com` couvre aussi `news.example.com` (`plan-imap.md`, section 2, « Sous-domaines »). Le filtre de confidentialité, « au moins une adresse de ce domaine a été vue », doit-il compter les sous-domaines ? Ce n'est pas dit.

## 3. Limites acceptées qu'on peut améliorer à faible coût

### 3.1 Les mails mis en Quarantine pendant le délai y restent

Le §9 accepte qu'un mail parte en Quarantine pendant qu'un Mac n'a pas encore lu une décision. Le §7 interdit tout rangement quand une décision arrive par la synchronisation. Le résultat : un expéditeur déjà décidé reste affiché dans la Quarantine, et l'utilisateur le traite une seconde fois.

Proposition : à la réception d'une décision, ranger seulement les mails de cet expéditeur qui sont *en Quarantine*, et uniquement eux. Si un autre Mac fait le même déplacement, ce n'est pas grave : un message disparu compte déjà comme un succès (§9).

### 3.2 Coût d'un document unique

Avec 10 000 adresses, chaque décision entraîne environ 1,3 Mo envoyé, puis environ 1,3 Mo téléchargé par chaque autre Mac. Sur une boîte partagée où l'on trie beaucoup, cela fait beaucoup de trafic.

- Compresser la pièce jointe (gzip, puis base64) diviserait le volume environ par 5.
- Il faut mesurer le coût du filtre « vue dans la boîte » à chaque écriture. Un `EXISTS` sur `message` et `message_address` par compte n'est rapide que si un index composite contient `account_id`.

### 3.3 Écritures concurrentes en boucle

Avec trois Mac ou plus qui interrogent au même moment, chacun peut fusionner les messages {1, 2}, écrire le sien, puis supprimer 1 et 2. Il reste à nouveau plusieurs messages, et la lecture suivante recommence. Ça finit par converger, mais un délai aléatoire avant chaque `push_config` réglerait la question.

### 3.4 Détails IMAP

- Il faut comparer `UIDVALIDITY` en plus de `UIDNEXT` et `HIGHESTMODSEQ` pour savoir si le dossier a changé.
- Il faut prévoir un serveur sans UIDPLUS : `UID EXPUNGE` n'y existe pas.
- Il vaut mieux ne pas repérer les messages de configuration par `SEARCH HEADER`, dont la prise en charge varie (notamment chez Gmail). Mieux vaut un `FETCH BODY.PEEK[HEADER.FIELDS (X-NICEMAILER-CONFIG)]` sur tous les messages du dossier, qui est petit.

### 3.5 Journalisation à l'activation

Activer la synchronisation sur une boîte déjà riche produit des milliers de lignes `audit_log` d'un coup. Il faut décider si elles sont regroupées (une ligne par activation, avec le détail ailleurs) ou gardées une par une.

## 4. Tests qui manquent au §12

- Une horloge en avance sur un Mac ne fait pas perdre la modification locale suivante sur l'autre (après correction de 1.2).
- Une décision automatique (`created_by = 'core'`) ne l'emporte pas sur une décision de l'utilisateur, même plus récente.
- Un horodatage dans le futur est plafonné ; un document trop gros est rejeté ; une valeur hors de l'enum est rejetée ; une règle sur un domaine public est rejetée.
- Le départage à date égale est déterministe pour les entrées à plusieurs champs (tags, groupes).
- Une décision reçue d'une boîte est republiée vers une autre boîte synchronisée où l'adresse a été vue.
- Une adresse vue pour la première fois dans une boîte entraîne la publication de sa décision existante.
- Avec Gmail, aucune copie du document ne s'accumule dans All Mail.
- La configuration est lue avant l'import initial et avant la création des dossiers du workflow.

## 5. Priorités

1. **Avant de coder** : 1.1, 1.2, 1.3 et 2.1. Ils touchent la justesse des données ou la sécurité.
2. **Avant de figer le format version 1** : 2.2 à 2.5 et 2.7. On ne pourra plus les changer une fois des documents écrits sur les serveurs.
3. **Ensuite** : 1.4 (avant d'ouvrir la fonction aux comptes Gmail), 2.6, 2.8 et la section 3.
