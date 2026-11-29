-- Configuração de TESTE do Prosody para o cliente XMPP do Lumia.
-- Feita para a rede de casa: permite login sem criptografia, para o
-- primeiro passo do spike A (TCP sem TLS). Nunca use assim na internet.

admins = { }

modules_enabled = {
    -- Básico de mensageria
    "roster";        -- lista de contatos
    "saslauth";      -- autenticação
    "tls";           -- STARTTLS (ativo quando houver certificado)
    "disco";         -- descoberta de serviços
    "ping";          -- XEP-0199
    "time"; "version"; "uptime";
    "private"; "vcard4"; "vcard_legacy";
    "blocklist";
    "pep";
    -- Recursos que o roadmap usa mais tarde
    "carbons";       -- XEP-0280
    "mam";           -- XEP-0313
    "smacks";        -- XEP-0198
    -- Acesso web (spike C)
    "websocket";
    "bosh";
    -- Administração pelo cliente
    "admin_adhoc";
    "admin_shell";   -- prosodyctl passwd/deluser/shell (socket local, só dentro do container)
    "http_files";    -- serve o cliente web de teste em http://<ip-do-servidor>:5280/web/
}

-- ===== SÓ PARA TESTES =====
c2s_require_encryption = false
allow_unencrypted_plain_auth = true
-- ==========================

allow_registration = false   -- contas criadas com prosodyctl adduser
authentication = "internal_hashed"
storage = "internal"

-- Certificado autoassinado de teste (lumia.test.crt/.key), montado pela stack.
-- Gerado no PC com openssl; os clientes precisam aceitar o certificado manualmente.
certificates = "/etc/prosody/certs"

-- WebSocket e BOSH em http://<ip-do-servidor>:5280/xmpp-websocket e /http-bind
http_ports = { 5280 }
http_interfaces = { "*" }
-- HTTPS em 5281 (certificado autoassinado): o navegador só libera a WebCrypto,
-- usada pelo login SCRAM do Converse, em página https. Em http o login trava.
https_ports = { 5281 }
https_interfaces = { "*" }
https_certificate = "/etc/prosody/certs/lumia.test.crt"
https_key = "/etc/prosody/certs/lumia.test.key"
consider_websocket_secure = true
cross_domain_websocket = true
consider_bosh_secure = true
cross_domain_bosh = true

-- Cliente web de teste (server/webclient/converse.html copiado como index.html).
-- http_default_host: acesso pelo IP (Host: 10.0.0.21) cai no VirtualHost lumia.test;
-- sem isso, /web só responde para Host: lumia.test e o navegador recebe 404.
http_default_host = "lumia.test"
http_files_dir = "/var/lib/prosody/www"
http_paths = { files = "/web" }

-- Log detalhado: mostra cada stanza que chega do Lumia.
-- O arquivo em /var/lib/prosody (pasta data/ no servidor) permite ler o log
-- por SSH sem acesso ao Docker.
log = {
    { levels = { min = "debug" }, to = "console" };
    { levels = { min = "debug" }, to = "file", filename = "/var/lib/prosody/prosody.log" };
}

-- Domínio de teste. Os clientes usam JIDs como teste1@lumia.test e
-- conectam no IP do servidor (host e domínio separados).
VirtualHost "lumia.test"
