import Foundation

/// Leitura publicada pelo coletor `telemetria-workers` (formato v1). Todo campo é opcional: ausente nunca vira zero.
public struct WorkerReading: Codable, Equatable, Sendable {
    public struct CPU: Codable, Equatable, Sendable { public var uso: Double?; public var temp: Double?; public var load1: Double? }
    /// `instalada_gb` é a soma dos pentes; `total_gb`, o que o kernel pode usar (sem a reserva do firmware).
    public struct RAM: Codable, Equatable, Sendable {
        public var usada_gb: Double?; public var total_gb: Double?; public var instalada_gb: Double?; public var swap_gb: Double?
        public var displayTotal: Double? { instalada_gb ?? total_gb }
    }

    /// `uso` é espaço ocupado (df); o widget mostra `ativo` (% do tempo com E/S, como o Monitor de Recursos) e as taxas, quando o coletor publicar.
    public struct SSD: Codable, Equatable, Sendable {
        public var uso: Double?; public var livre_gb: Double?; public var temp: Double?
        public var ativo: Double?; public var leitura_bs: Double?; public var escrita_bs: Double?
    }
    public struct GPUProcess: Codable, Equatable, Sendable { public var pid: Int?; public var vram_mb: Double?; public var nome: String? }
    public struct GPU: Codable, Equatable, Sendable {
        public var uso: Double?; public var temp: Double?; public var vram_mb: Double?; public var vram_total_mb: Double?
        public var watts: Double?; public var processos: [GPUProcess]?
    }
    public struct Process: Codable, Equatable, Sendable { public var pid: Int?; public var cpu: Double?; public var ram_mb: Double?; public var nome: String?; public var cmd: String? }
    public var v: Int?
    public var host: String?
    public var ts: Double?
    public var hora: String?
    public var recebido: Double?
    public var cpu: CPU?
    public var ram: RAM?
    public var ssd: SSD?
    public var gpu: GPU?
    public var ventoinhas_rpm: [Double]?
    public var perfil: String?
    public var top_cpu: [Process]?
    /// Sessões do Claude Code abertas no worker, quando o coletor publicar.
    public var claude_sessoes: Int?
    /// Segundos desde o boot, no momento da leitura, quando o coletor publicar.
    public var uptime_s: Double?
    /// Fila de trabalho e desligamento por ociosidade; ausente ou `null` em worker com coletor antigo.
    public var fila: Fila?
    /// Contas de IA configuradas na máquina; ausente ou `null` em coletor antigo.
    public var ia: IA?
    /// Uso por pessoa (máquina compartilhada); ausente, `null` ou de tipo trocado = a máquina não publica.
    public var usuarios: Usuarios?
    /// Espaço por volume (NAS); ausente, `null`, de tipo trocado ou sem item válido = a máquina não publica.
    public var volumes: [Volume]?
    /// Discos físicos (id e temperatura), para a temperatura de cada volume de um PC; ausente em coletor antigo.
    public var discos: [Disco]?
    /// Contêineres do servidor de arquivos (raiz da leitura): o rodapé do cartão deles os mostra no lugar dos processos.
    public var conteineres: [Container]?

    /// Bloco `ia` (esquema v1). Decodificação tolerante: tipo trocado vira ausente; só clientes conhecidos, um por cliente, na ordem fixa.
    public struct IA: Codable, Equatable, Sendable {
        public static let clients = ["claude", "codex", "kiro", "antigravity"]
        public var v: Int?
        public var contas: [Account]
        public init(v: Int? = 1, contas: [Account] = []) { self.v = v; self.contas = contas }
    }
    public struct Account: Codable, Equatable, Sendable {
        public var cliente: String?; public var conta: String?; public var plano: String?
        public var lido: Double?; public var erro: String?; public var janelas: [QuotaWindow]
        /// Identidade da conta (esquema de várias contas): `id` do produtor, `principal`, `chave` (início do SHA-256 da identidade)
        /// e `rotulo`. O rótulo de outros produtores não diz qual é a conta do Desktop: só o `id` conta.
        public var id: String?; public var principal: Bool?; public var chave: String?; public var rotulo: String?
        /// Sessões abertas da conta, quando o produtor as publica (só o Mac, para as contas do Claude); ausente = não mostra.
        public var sessoes: Int?
        public init(cliente: String? = nil, conta: String? = nil, plano: String? = nil, lido: Double? = nil, erro: String? = nil, janelas: [QuotaWindow] = [],
                    id: String? = nil, principal: Bool? = nil, chave: String? = nil, rotulo: String? = nil, sessoes: Int? = nil) {
            self.cliente = cliente; self.conta = conta; self.plano = plano; self.lido = lido; self.erro = erro; self.janelas = janelas
            self.id = id; self.principal = principal; self.chave = chave; self.rotulo = rotulo; self.sessoes = sessoes
        }
        /// Conta do Claude Desktop publicada pelo NexoBar do Mac.
        public static let desktopID = "claude:desktop"
        public var isDesktop: Bool { id == Self.desktopID }
    }
    public struct QuotaWindow: Codable, Equatable, Sendable {
        public var id: String?; public var nome: String?; public var uso: Double?; public var reset: Double?
        /// `modelo` nas janelas por modelo (contrato G01a); ausente nas janelas da conta.
        public var escopo: String?
        public init(id: String? = nil, nome: String? = nil, uso: Double? = nil, reset: Double? = nil, escopo: String? = nil) {
            self.id = id; self.nome = nome; self.uso = uso; self.reset = reset; self.escopo = escopo
        }
    }

    /// Bloco `fila` da leitura. A decodificação nunca falha: campo com tipo trocado vira nil e o resto da leitura sobrevive.
    public struct Fila: Codable, Equatable, Sendable {
        public var item_atual: String?; public var itens_rodando: [String]?; public var ultimo_item: LastItem?
        public var ocupado: Bool?; public var ultimo_ocupado_ts: Double?; public var ocioso_min: Double?
        public var manter_ate: Double?; public var desliga_em: Double?
        public init(item_atual: String? = nil, itens_rodando: [String]? = nil, ultimo_item: LastItem? = nil, ocupado: Bool? = nil,
                    ultimo_ocupado_ts: Double? = nil, ocioso_min: Double? = nil, manter_ate: Double? = nil, desliga_em: Double? = nil) {
            self.item_atual = item_atual; self.itens_rodando = itens_rodando; self.ultimo_item = ultimo_item; self.ocupado = ocupado
            self.ultimo_ocupado_ts = ultimo_ocupado_ts; self.ocioso_min = ocioso_min; self.manter_ate = manter_ate; self.desliga_em = desliga_em
        }
    }
    public struct LastItem: Codable, Equatable, Sendable {
        public var id: String?; public var estado: String?; public var inicio_ts: Double?; public var fim_ts: Double?; public var fim: String?
        public init(id: String? = nil, estado: String? = nil, inicio_ts: Double? = nil, fim_ts: Double? = nil, fim: String? = nil) {
            self.id = id; self.estado = estado; self.inicio_ts = inicio_ts; self.fim_ts = fim_ts; self.fim = fim
        }
    }

    public var topCPU: Process? { topProcesses.first }
    /// Até três processos com mais CPU, do maior para o menor; só os que arredondam para 1% ou mais.
    public var topProcesses: [Process] {
        Array((top_cpu ?? []).filter { ($0.cpu ?? 0).rounded() >= 1 }.sorted { ($0.cpu ?? -1) > ($1.cpu ?? -1) }.prefix(3))
    }
    public var topGPU: GPUProcess? { gpu?.processos?.max { ($0.vram_mb ?? -1) < ($1.vram_mb ?? -1) } }
}

extension WorkerReading.Fila {
    private enum CodingKeys: String, CodingKey {
        case item_atual, itens_rodando, ultimo_item, ocupado, ultimo_ocupado_ts, ocioso_min, manter_ate, desliga_em
    }
    public init(from decoder: Decoder) throws {
        self.init()
        guard let c = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        item_atual = (try? c.decodeIfPresent(String.self, forKey: .item_atual)) ?? nil
        itens_rodando = (try? c.decodeIfPresent([String].self, forKey: .itens_rodando)) ?? nil
        ultimo_item = (try? c.decodeIfPresent(WorkerReading.LastItem.self, forKey: .ultimo_item)) ?? nil
        ocupado = (try? c.decodeIfPresent(Bool.self, forKey: .ocupado)) ?? nil
        ultimo_ocupado_ts = (try? c.decodeIfPresent(Double.self, forKey: .ultimo_ocupado_ts)) ?? nil
        ocioso_min = (try? c.decodeIfPresent(Double.self, forKey: .ocioso_min)) ?? nil
        manter_ate = (try? c.decodeIfPresent(Double.self, forKey: .manter_ate)) ?? nil
        desliga_em = (try? c.decodeIfPresent(Double.self, forKey: .desliga_em)) ?? nil
    }
}

extension WorkerReading.LastItem {
    private enum CodingKeys: String, CodingKey { case id, estado, inicio_ts, fim_ts, fim }
    public init(from decoder: Decoder) throws {
        self.init()
        guard let c = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        id = (try? c.decodeIfPresent(String.self, forKey: .id)) ?? nil
        estado = (try? c.decodeIfPresent(String.self, forKey: .estado)) ?? nil
        inicio_ts = (try? c.decodeIfPresent(Double.self, forKey: .inicio_ts)) ?? nil
        fim_ts = (try? c.decodeIfPresent(Double.self, forKey: .fim_ts)) ?? nil
        fim = (try? c.decodeIfPresent(String.self, forKey: .fim)) ?? nil
    }
}

/// Decodifica um elemento de array sem falhar, para um item com tipo trocado não derrubar os vizinhos.
struct Lenient<T: Decodable>: Decodable {
    var value: T?
    init(from decoder: Decoder) throws { value = try? T(from: decoder) }
}

extension WorkerReading.IA {
    private enum CodingKeys: String, CodingKey { case v, contas }
    public init(from decoder: Decoder) throws {
        self.init(v: nil)
        guard let c = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        v = (try? c.decodeIfPresent(Int.self, forKey: .v)) ?? nil
        let all = ((try? c.decodeIfPresent([Lenient<WorkerReading.Account>].self, forKey: .contas)) ?? nil)?.compactMap(\.value) ?? []
        contas = Self.clients.flatMap { client in Self.accounts(of: client, in: all) }
    }

    /// Contas de um cliente: as de `id` diferente, com a principal primeiro e sem `id` nem `chave` repetidos. Sem nenhum `id`
    /// (coletor antigo), só a primeira, como antes.
    static func accounts(of client: String, in all: [WorkerReading.Account]) -> [WorkerReading.Account] {
        let mine = all.filter { $0.cliente == client }
        let withID = mine.filter { $0.id != nil }
        guard !withID.isEmpty else { return Array(mine.prefix(1)) }
        let ordered = withID.filter { $0.principal == true } + withID.filter { $0.principal != true }
        var ids = Set<String>(), keys = Set<String>()
        return ordered.filter { account in
            guard let id = account.id, ids.insert(id).inserted else { return false }
            if let key = account.chave, !keys.insert(key).inserted { return false }
            return true
        }
    }
}

extension WorkerReading.Account {
    /// Nome do plano do Kiro, igual em todas as máquinas ("Pro Max", "Pro+", "Pro"): sem o prefixo "Kiro", com a inicial de cada
    /// palavra em maiúscula e o resto em minúscula. Vazio e "Unknown" não são plano. Mesma regra do coletor (`nome_plano`).
    public static func kiroPlanName(_ raw: String) -> String? {
        var text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.count > 4, text.prefix(4).lowercased() == "kiro", text.dropFirst(4).first?.isWhitespace == true {
            text = text.dropFirst(4).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        guard !text.isEmpty, text.count <= 40, text.lowercased() != "unknown", !text.contains(where: { $0.isNewline }) else { return nil }
        var result = "", start = true
        for ch in text {
            result += start ? ch.uppercased() : ch.lowercased()
            start = !(ch.isLetter || ch.isNumber)
        }
        return result
    }

    /// Plano todo em minúsculas ("prolite") ganha a primeira maiúscula; os demais ficam como vieram.
    static func displayPlan(_ plan: String) -> String {
        plan == plan.lowercased() ? plan.prefix(1).uppercased() + plan.dropFirst() : plan
    }
    private enum CodingKeys: String, CodingKey { case cliente, conta, plano, lido, erro, janelas, id, principal, chave, rotulo, sessoes }
    public init(from decoder: Decoder) throws {
        self.init()
        guard let c = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        cliente = ((try? c.decodeIfPresent(String.self, forKey: .cliente)) ?? nil)?.lowercased()
        // O e-mail nunca aparece inteiro: produtor antigo que o grave sem máscara é mascarado aqui. E-mail sem máscara possível some.
        conta = ((try? c.decodeIfPresent(String.self, forKey: .conta)) ?? nil)?.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty
            .flatMap { $0.contains("@") ? AccountIdentity.maskEmail($0) : $0 }
        id = ((try? c.decodeIfPresent(String.self, forKey: .id)) ?? nil)?.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty
        principal = (try? c.decodeIfPresent(Bool.self, forKey: .principal)) ?? nil
        chave = ((try? c.decodeIfPresent(String.self, forKey: .chave)) ?? nil)?.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty
        rotulo = ((try? c.decodeIfPresent(String.self, forKey: .rotulo)) ?? nil)?.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty
        let rawPlan = ((try? c.decodeIfPresent(String.self, forKey: .plano)) ?? nil)?.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty
        // Outros produtores publicam "Prolite" para o Codex; só o Codex tem esses nomes (o "Pro" do Kiro não muda).
        plano = cliente == "kiro" ? rawPlan.flatMap(Self.kiroPlanName)
            : rawPlan.map { (cliente == "codex" ? Self.codexPlanName($0) : nil) ?? Self.displayPlan($0) }
        lido = (try? c.decodeIfPresent(Double.self, forKey: .lido)) ?? nil
        sessoes = ((try? c.decodeIfPresent(Int.self, forKey: .sessoes)) ?? nil).flatMap { $0 >= 0 ? $0 : nil }
        erro = ((try? c.decodeIfPresent(String.self, forKey: .erro)) ?? nil)?.trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty
        let windows = ((try? c.decodeIfPresent([Lenient<WorkerReading.QuotaWindow>].self, forKey: .janelas)) ?? nil)?.compactMap(\.value) ?? []
        // Janela sem id nem nome não é janela real; `escopo` diferente de "modelo" é inválido pelo contrato.
        janelas = windows.filter { ($0.id != nil || $0.nome != nil) && ($0.escopo == nil || $0.escopo == "modelo") }
    }
}

extension WorkerReading.QuotaWindow {
    private enum CodingKeys: String, CodingKey { case id, nome, uso, reset, escopo }
    public init(from decoder: Decoder) throws {
        self.init()
        guard let c = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        escopo = ((try? c.decodeIfPresent(String.self, forKey: .escopo)) ?? nil)?.nonEmpty
        id = ((try? c.decodeIfPresent(String.self, forKey: .id)) ?? nil)?.nonEmpty
        nome = ((try? c.decodeIfPresent(String.self, forKey: .nome)) ?? nil)?.nonEmpty
        uso = ((try? c.decodeIfPresent(Double.self, forKey: .uso)) ?? nil).flatMap { $0.isFinite && $0 >= 0 ? $0 : nil }
        reset = ((try? c.decodeIfPresent(Double.self, forKey: .reset)) ?? nil).flatMap { $0.isFinite && $0 > 0 ? $0 : nil }
    }
}

extension String {
    var nonEmpty: String? { isEmpty ? nil : self }
}

public struct WorkerConnection: Codable, Equatable, Sendable {
    public enum State: String, Codable, Sendable { case conectando, conectado, desconectado }
    public var estado: State?
    public var detalhe: String?
    public var desde: Double?
}

public struct WorkerSnapshot: Equatable, Sendable, Identifiable {
    public var id: String
    public var reading: WorkerReading?
    public var connection: WorkerConnection?
    /// Apelido escolhido ao clicar no cartão.
    public var nickname: String?
    /// Posição do widget que o cartão ocupa (o clique edita essa posição); nil fora das quatro posições e nos cartões
    /// de um widget com escolha própria de máquinas (`WorkersSelection`), cujo clique usa o nome da máquina.
    public var position: Int?
    /// O NexoBar está tentando acordar este worker (ver `WakeMarks`).
    public var waking = false
    /// Contas de IA que o widget esconde neste PC, escolhidas ao clicar no cartão. Filtro de exibição: a leitura não muda.
    public var hiddenAccounts: Set<String> = []
    /// Cor fixa de cada pessoa desta máquina (nome → índice da paleta), do `cores-usuarios.json`; pessoa fora do mapa é neutra.
    public var userColors: [String: Int] = [:]

    /// Contas da leitura menos as ocultas, na ordem do coletor.
    public var visibleAccounts: [WorkerReading.Account] {
        (reading?.ia?.contas ?? []).filter { !hiddenAccounts.contains($0.cliente ?? "") }
    }
    /// Seções da coluna do cartão (contas, usuários, volumes), na ordem em que aparecem.
    public var columnSections: [CardSection] { CardSection.sections(for: self) }
    /// Falso só com todos os clientes conhecidos ocultos: aí a seção de contas some do cartão. Com algum cliente marcado,
    /// a seção fica, mesmo sem conta na leitura ("—").
    public var showsAccounts: Bool { !WorkerReading.IA.clients.allSatisfy(hiddenAccounts.contains) }

    public init(id: String, reading: WorkerReading?, connection: WorkerConnection?, nickname: String? = nil) {
        self.id = id; self.reading = reading; self.connection = connection; self.nickname = nickname
    }

    public var displayName: String {
        if let nickname = nickname?.trimmingCharacters(in: .whitespacesAndNewlines), !nickname.isEmpty { return nickname }
        return Self.defaultName(id: id, host: reading?.host)
    }
    /// Nome sem apelido: worker sem o prefixo "worker-"; o Mac, pelo nome do computador.
    public static func defaultName(id: String, host: String?) -> String {
        if id.hasPrefix("worker-") { return String(id.dropFirst(7)) }
        return host ?? id
    }
    /// Momento em que o Mac recebeu a leitura; sem ele, a hora do worker.
    public var receivedAt: Date? { (reading?.recebido ?? reading?.ts).map { Date(timeIntervalSince1970: $0) } }
    public var sampledAt: Date? { (reading?.ts ?? reading?.recebido).map { Date(timeIntervalSince1970: $0) } }
    public var staleAt: Date? { receivedAt?.addingTimeInterval(WorkersTelemetry.staleAfter) }

    public func isStale(at now: Date) -> Bool {
        if connection?.estado != nil && connection?.estado != .conectado { return true }
        guard let staleAt else { return true }
        return now > staleAt
    }
}

public enum WorkersTelemetry {
    /// Sem leitura nova do coletor por este tempo, o cartão fica desatualizado. Medido em 08/12/2026: com o Mac sobrecarregado (load ~200), o coletor (telemetria-workers.sh) ficou até 116 s sem gravar, ao mesmo tempo para todos os workers; 60 s gerava alerta falso. Worker desligado ou sem SSH aparece pelo `.estado.json`, na hora.
    public static let staleAfter: TimeInterval = 150
    public static let widgetKind = "workers-telemetria"
    public static let folderName = "workers-telemetria"

    /// Home real do usuário; no sandbox, `homeDirectoryForCurrentUser` aponta para o contêiner.
    public static var defaultDirectory: URL {
        let home = getpwuid(getuid()).flatMap { String(validatingUTF8: $0.pointee.pw_dir) } ?? NSHomeDirectory()
        return URL(fileURLWithPath: home, isDirectory: true).appendingPathComponent("Library/Application Support/\(folderName)", isDirectory: true)
    }

    /// Histórico de 30 s por dia (`<worker>/AAAA-MM-DD.jsonl`), ainda não exibido.
    public static func historyURL(worker: String, day: Date, directory: URL = defaultDirectory, calendar: Calendar = .current) -> URL {
        let c = calendar.dateComponents([.year, .month, .day], from: day)
        let name = String(format: "%04d-%02d-%02d.jsonl", c.year ?? 0, c.month ?? 0, c.day ?? 0)
        return directory.appendingPathComponent(worker, isDirectory: true).appendingPathComponent(name)
    }

    /// Pasta do NexoBar lida pelo widget: leitura do próprio Mac (`mac.json`) e a escolha de posições e apelidos.
    public static var appDirectory: URL {
        defaultDirectory.deletingLastPathComponent().appendingPathComponent("NexoBar/widget-workers", isDirectory: true)
    }
    public static let macID = "mac"

    /// Workers do coletor e o Mac, gravado pelo NexoBar no mesmo formato.
    public static func loadAll(workers: URL = defaultDirectory, app: URL = appDirectory, now: Date = Date()) -> [WorkerSnapshot] {
        let waking = WakeMarks.load(directory: app, now: now)
        let colors = UserColorBook.load(directory: app)
        return (load(directory: workers).filter { $0.id != macID } + load(directory: app).filter { $0.id == macID })
            .map { var w = $0; w.waking = waking.contains(w.id); w.userColors = colors.colors(for: w.id); return w }
    }

    public static func load(directory: URL = defaultDirectory) -> [WorkerSnapshot] {
        let files = (try? FileManager.default.contentsOfDirectory(atPath: directory.path)) ?? []
        var ids = Set<String>()
        for file in files where file.hasSuffix(".json") && file != WidgetLayoutConfig.fileName && file != WakeMarks.fileName && file != UserColorBook.fileName {
            ids.insert(file.hasSuffix(".estado.json") ? String(file.dropLast(12)) : String(file.dropLast(5)))
        }
        let decoder = JSONDecoder()
        func read<T: Decodable>(_ name: String) -> T? {
            guard let data = try? Data(contentsOf: directory.appendingPathComponent(name)) else { return nil }
            return try? decoder.decode(T.self, from: data)
        }
        return ids.sorted().map { WorkerSnapshot(id: $0, reading: read("\($0).json"), connection: read("\($0).estado.json")) }
    }

    /// Datas em que algum cartão muda de fresco para desatualizado, para a timeline marcar sem depender de recarga.
    public static func transitionDates(_ workers: [WorkerSnapshot], after now: Date) -> [Date] {
        Array(Set(workers.compactMap { w in w.isStale(at: now) ? nil : w.staleAt?.addingTimeInterval(1) })).filter { $0 > now }.sorted()
    }

    /// Intervalo mínimo entre recargas só por valor visível diferente. Deve ficar abaixo de `staleAfter` (150 s), senão os
    /// cartões piscam como desatualizados entre uma recarga e outra.
    public static let minReloadInterval: TimeInterval = 15

    /// Assinaturas do que o widget mostra, para o app só pedir recarga quando algo mudou.
    /// - `structural`: estado de conexão dos workers, posições, marcas de "acordando", conjunto de arquivos e de ids
    ///   desatualizados. Mudança aqui recarrega na hora.
    /// - `reading`: os textos que os cartões exibem (`displaySignature`). Recarga limitada por `minReloadInterval`.
    public struct Signatures: Equatable, Sendable {
        public var structural: String
        public var reading: String
        public init(structural: String = "", reading: String = "") { self.structural = structural; self.reading = reading }
    }

    public static func signatures(workers: URL = defaultDirectory, app: URL = appDirectory, now: Date = Date()) -> Signatures {
        var structural: [String] = []
        for directory in [workers, app] {
            let files = ((try? FileManager.default.contentsOfDirectory(atPath: directory.path)) ?? []).filter { $0.hasSuffix(".json") }.sorted()
            for name in files {
                if name.hasSuffix(".estado.json") || name == WidgetLayoutConfig.fileName || name == WakeMarks.fileName || name == UserColorBook.fileName {
                    let attributes = try? FileManager.default.attributesOfItem(atPath: directory.appendingPathComponent(name).path)
                    let date = (attributes?[.modificationDate] as? Date)?.timeIntervalSince1970 ?? 0
                    structural.append("\(name)@\(date)")
                } else {
                    structural.append(name)
                }
            }
        }
        let all = loadAll(workers: workers, app: app, now: now)
        let stale = all.filter { $0.isStale(at: now) }.map(\.id).sorted()
        structural.append("stale:" + stale.joined(separator: ","))
        let arranged = WorkersLayout.arrange(all, config: WidgetLayoutConfig.load(directory: app))
        // O widget de uso por usuário mostra qualquer máquina que publique `usuarios`, também as fora das quatro posições.
        let users = all.map { UsersWidget.displaySignature($0, now: now) }.filter { !$0.isEmpty }.joined(separator: "\n")
        return Signatures(structural: structural.joined(separator: "|"), reading: displaySignature(arranged, now: now) + "\u{2}" + users)
    }

    /// Texto de tudo que `WorkerCard` (WorkersWidget.swift) exibe, em qualquer tamanho do widget: espelha as chamadas
    /// `WorkerFormat.*` da view. Mexeu na view? Atualize aqui. Campo a mais só custa recarga; campo a menos deixa o widget velho.
    /// Inclui a hora da amostra (HH:mm:ss): cada leitura nova muda a assinatura, e é isso que mantém o cartão fresco.
    public static func displaySignature(_ workers: [WorkerSnapshot], now: Date) -> String {
        workers.map { displaySignature($0, now: now) }.joined(separator: "\n")
    }

    static func displaySignature(_ w: WorkerSnapshot, now: Date) -> String {
        let stale = w.isStale(at: now)
        var f: [String] = [
            w.id, "\(w.position.map(String.init) ?? "-")", w.displayName, "acc:\(w.showsAccounts)", "wake:\(w.waking)", "stale:\(stale)",
            w.connection?.estado?.rawValue ?? "-", w.connection?.detalhe ?? "-",
            stale ? WorkerFormat.age(from: w.receivedAt, to: now) : "-",
        ]
        guard let r = w.reading else { return f.joined(separator: "\u{1}") }
        let gpuActive = !stale && WorkerActivity.gpuActive(r), cpuActive = !stale && WorkerActivity.cpuActive(r)
        f += ["g:\(gpuActive)", "c:\(cpuActive)"]
        f += [WorkerFormat.percent(r.cpu?.uso), WorkerFormat.temperature(r.cpu?.temp), WorkerFormat.load(r.cpu?.load1)]
        if let gpu = r.gpu {
            f += ["gpu", WorkerFormat.percent(gpu.uso), WorkerFormat.temperature(gpu.temp), "\(gpu.watts != nil || gpu.vram_total_mb != nil)", WorkerFormat.watts(gpu.watts),
                  "\(gpu.vram_total_mb != nil)", WorkerFormat.vram(used: gpu.vram_mb, total: gpu.vram_total_mb)]
        } else { f.append("nogpu") }
        f += [WorkerFormat.percent(r.ssd?.ativo), WorkerFormat.temperature(r.ssd?.temp), WorkerFormat.gigabytes(r.ssd?.livre_gb),
              WorkerFormat.rates(read: r.ssd?.leitura_bs, write: r.ssd?.escrita_bs) ?? "-"]
        f += [WorkerFormat.gigabytes(r.ram?.usada_gb), WorkerFormat.gigabytes(r.ram?.displayTotal), WorkerFormat.gigabytes(r.ram?.swap_gb), WorkerFormat.fans(r.ventoinhas_rpm)]
        f += columnSignature(w, r, stale: stale)
        f.append(CardLines.signature(r))
        f.append(ContainerLines.signature(r))
        f.append(PCDisks.signature(r, stale: stale))
        f += r.topProcesses.map { "\($0.nome ?? WorkerFormat.missing)=\(WorkerFormat.percent($0.cpu))" }
        f.append(r.topGPU.map { "\($0.nome ?? WorkerFormat.missing)=\(WorkerFormat.megabytesAsGB($0.vram_mb))" } ?? "-")
        f += [WorkerFormat.queueItem(id: w.id, fila: r.fila, now: now) ?? "-",
              WorkerFormat.shutdown(id: w.id, fila: r.fila, now: now) ?? "-",
              WorkerFormat.shutdown(id: w.id, fila: r.fila, now: now, next24h: true) ?? "-",
              WorkerFormat.shutdown(id: w.id, fila: r.fila, now: now, short: true, next24h: true) ?? "-"]
        f.append(WorkerFormat.time(w.sampledAt))
        f.append(WorkerFormat.uptime(r.uptime_s))
        for account in w.visibleAccounts {
            let dimmed = stale || WorkerFormat.aiStale(account, now: now)
            let quotas = account.accountWindows.isEmpty ? (account.erro ?? WorkerFormat.missing)
                : WorkerFormat.aiQuotas(account, now: now).map { "\($0.text)/\($0.level)" }.joined(separator: ",")
            let model = WorkerFormat.aiModelQuota(account, now: now).map { "\($0.text)/\($0.level)" } ?? "-"
            f.append("ia:\(account.cliente ?? "-")|\(account.id ?? "-")|\(account.plano ?? "-")|\(account.conta ?? "-")|\(dimmed)|\(quotas)|\(model)|\(account.sessoes ?? -1)")
        }
        return f.joined(separator: "\u{1}")
    }

    /// O que as seções de usuários e volumes exibem. A tabela já vem ordenada: a ordem dos itens publicados não conta.
    private static func columnSignature(_ w: WorkerSnapshot, _ r: WorkerReading, stale: Bool) -> [String] {
        var f = ["sec:" + w.columnSections.map(\.rawValue).joined(separator: ",")]
        if let users = r.usuarios {
            f.append("usr:\(UserRanking.windowText(users.janela_s) ?? "-")")
            f.append(UserTable.signature(UserTable.make(r, colors: w.userColors)))
        }
        if let volumes = r.volumes {
            f.append("vol:" + volumes.map { "\($0.nome)=\(WorkerFormat.volumeSpace($0))|\(WorkerFormat.volumeShort($0))|\(stale ? "-" : "\(QuotaLevel(volumePercent: $0.usedPercent))")" }.joined(separator: ","))
        }
        return f
    }

    /// Decide se o app pede `reloadTimelines`. `previous` é a assinatura da última recarga pedida (nil: nunca pediu).
    /// A estrutural recarrega sempre; a dos valores exibidos só depois de `minReloadInterval` desde `lastReload`.
    public static func shouldReload(previous: Signatures?, current: Signatures, lastReload: Date?, now: Date) -> Bool {
        guard let previous, let lastReload else { return true }
        if current.structural != previous.structural { return true }
        return current.reading != previous.reading && now.timeIntervalSince(lastReload) >= minReloadInterval
    }
}

/// Workers que o NexoBar está acordando (`acordando.json`: id → início). Uma marca vale no máximo `limit`, o tempo
/// que o acordar.sh espera, para um app encerrado no meio não deixar o cartão "acordando" para sempre.
public enum WakeMarks {
    public static let fileName = "acordando.json"
    public static let limit: TimeInterval = 5 * 60

    public static func load(directory: URL = WorkersTelemetry.appDirectory, now: Date = Date()) -> Set<String> {
        guard let data = try? Data(contentsOf: directory.appendingPathComponent(fileName)),
              let marks = try? JSONDecoder().decode([String: Double].self, from: data) else { return [] }
        return Set(marks.filter { now.timeIntervalSince1970 - $0.value < limit && $0.value <= now.timeIntervalSince1970 + 5 }.keys)
    }

    public static func set(_ id: String, waking: Bool, directory: URL = WorkersTelemetry.appDirectory, now: Date = Date()) throws {
        let url = directory.appendingPathComponent(fileName)
        var marks = (try? JSONDecoder().decode([String: Double].self, from: Data(contentsOf: url))) ?? [:]
        marks[id] = waking ? now.timeIntervalSince1970 : nil
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try JSONEncoder().encode(marks).write(to: url, options: .atomic)
    }
}

/// Escolhas feitas ao clicar num cartão do widget: o PC de cada posição, o apelido e as contas de IA ocultas de cada PC.
public struct WidgetLayoutConfig: Codable, Equatable, Sendable {
    public static let fileName = "posicoes.json"
    public static let positions = 4
    /// PC escolhido em cada posição; nil deixa a posição no automático.
    public var ordem: [String?]
    /// Apelido por PC, não por posição: acompanha o PC se ele mudar de lugar.
    public var apelidos: [String: String]
    /// Contas de IA ocultas por PC (`WorkerReading.IA.clients`), que acompanham o PC como o apelido. Grava as ocultas, não
    /// as marcadas: PC sem chave mostra todas, e um cliente novo nasce visível.
    public var contasOcultas: [String: [String]]

    public init(ordem: [String?] = Array(repeating: nil, count: positions), apelidos: [String: String] = [:], contasOcultas: [String: [String]] = [:]) {
        self.ordem = Array((ordem + Array(repeating: nil, count: Self.positions)).prefix(Self.positions)); self.apelidos = apelidos
        self.contasOcultas = contasOcultas.compactMapValues(Self.normalizedHidden)
    }

    /// Só clientes conhecidos, sem repetição, na ordem de `IA.clients`; lista vazia vira ausência (todas visíveis).
    static func normalizedHidden<S: Sequence>(_ clients: S) -> [String]? where S.Element == String {
        let set = Set(clients.map { $0.lowercased() })
        let list = WorkerReading.IA.clients.filter(set.contains)
        return list.isEmpty ? nil : list
    }

    private enum CodingKeys: String, CodingKey { case ordem, apelidos, contasOcultas }
    /// Tolerante: arquivo antigo sem `contasOcultas`, ou com um campo de tipo trocado, mantém o resto das escolhas.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init(ordem: ((try? c.decodeIfPresent([String?].self, forKey: .ordem)) ?? nil) ?? [],
                  apelidos: ((try? c.decodeIfPresent([String: String].self, forKey: .apelidos)) ?? nil) ?? [:],
                  contasOcultas: ((try? c.decodeIfPresent([String: [String]].self, forKey: .contasOcultas)) ?? nil) ?? [:])
    }

    public func hiddenAccounts(of worker: String) -> Set<String> { Set(contasOcultas[worker] ?? []) }

    public static func load(directory: URL = WorkersTelemetry.appDirectory) -> WidgetLayoutConfig {
        guard let data = try? Data(contentsOf: directory.appendingPathComponent(fileName)),
              let value = try? JSONDecoder().decode(Self.self, from: data) else { return Self() }
        return value
    }

    public func save(directory: URL = WorkersTelemetry.appDirectory) throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let encoder = JSONEncoder(); encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        try encoder.encode(self).write(to: directory.appendingPathComponent(Self.fileName), options: .atomic)
    }

    /// Põe `worker` na posição; se ele já estava em outra, as duas trocam. Apelido vazio volta ao nome original.
    /// `hiddenAccounts` nil não mexe nas contas ocultas do PC; conjunto vazio volta a mostrar todas.
    public mutating func assign(position: Int, worker: String?, nickname: String?, hiddenAccounts: Set<String>? = nil) {
        guard ordem.indices.contains(position) else { return }
        if let worker, let other = ordem.firstIndex(of: worker), other != position { ordem[other] = ordem[position] }
        ordem[position] = worker
        if let worker { update(worker: worker, nickname: nickname, hiddenAccounts: hiddenAccounts) }
    }

    /// Apelido e contas ocultas de um PC, sem mexer na ordem das posições. Valem para todos os widgets. Apelido vazio volta
    /// ao nome original; `hiddenAccounts` nil não mexe nas contas ocultas, e conjunto vazio volta a mostrar todas.
    public mutating func update(worker: String, nickname: String?, hiddenAccounts: Set<String>? = nil) {
        let trimmed = nickname?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        apelidos[worker] = trimmed.isEmpty ? nil : trimmed
        if let hiddenAccounts { contasOcultas[worker] = Self.normalizedHidden(hiddenAccounts) }
    }
}

/// Monta os cartões na ordem das posições.
public enum WorkersLayout {
    /// Cada posição mostra o PC escolhido nela ou, no automático, o próximo ainda não mostrado: o Mac primeiro, depois os
    /// workers em ordem alfabética. Cada cartão leva a posição que o clique edita. PC escolhido sem leitura nem estado na
    /// pasta (máquina que saiu, arquivo arquivado) é ignorado só na exibição: a posição volta ao automático e o `posicoes.json`
    /// não muda, então o PC que voltar reocupa a posição. Os apelidos e as contas ocultas valem para o PC onde ele estiver.
    public static func arrange(_ workers: [WorkerSnapshot], config: WidgetLayoutConfig) -> [WorkerSnapshot] {
        var remaining = workers.sorted { rank($0) < rank($1) }
        let order = presentOrder(config.ordem, present: Set(workers.map(\.id)))
        let chosen = Set(order.compactMap { $0 })
        var result: [WorkerSnapshot] = []
        for (position, slot) in order.enumerated() {
            var worker: WorkerSnapshot
            if let id = slot, !result.contains(where: { $0.id == id }) {
                guard let index = remaining.firstIndex(where: { $0.id == id }) else { continue }
                worker = remaining.remove(at: index)
            } else if let index = remaining.firstIndex(where: { !chosen.contains($0.id) }) {
                worker = remaining.remove(at: index)
            } else { continue }
            worker.position = position
            result.append(worker)
        }
        return (result + remaining).map { var w = $0; w.nickname = config.apelidos[w.id]; w.hiddenAccounts = config.hiddenAccounts(of: w.id); return w }
    }

    /// Ordem automática: o Mac primeiro, depois os workers em ordem alfabética.
    static func rank(_ w: WorkerSnapshot) -> (Int, String) { (w.id == WorkersTelemetry.macID ? 0 : 1, w.id) }

    /// `ordem` sem os ids que não estão em `present`: a posição desses fica automática (nil).
    static func presentOrder(_ ordem: [String?], present: Set<String>) -> [String?] {
        ordem.map { $0.flatMap { present.contains($0) ? $0 : nil } }
    }

    /// Opções do seletor "Mostrar": só PCs presentes na pasta, em ordem de id.
    public static func pickerOptions(_ shown: [WorkerSnapshot]) -> [(id: String, name: String)] {
        shown.sorted { $0.id < $1.id }.map { (id: $0.id, name: WorkerSnapshot.defaultName(id: $0.id, host: $0.reading?.host)) }
    }

    /// PC escolhido na posição para o seletor; "" (Automático) se a posição está livre ou guarda um PC ausente da pasta.
    public static func pickerSelection(config: WidgetLayoutConfig, position: Int, present: Set<String>) -> String {
        guard config.ordem.indices.contains(position), let id = config.ordem[position], present.contains(id) else { return "" }
        return id
    }
}

/// Atividade do worker pela leitura, independente por recurso. Dado ausente não é atividade.
public enum WorkerActivity {
    /// GPU acima de 10%: o mesmo limiar do desligar-ocioso do `~/.agents`.
    public static let gpuThreshold = 10.0
    /// CPU a partir de 50%: render ou outro trabalho pesado.
    public static let cpuThreshold = 50.0
    public static func gpuActive(_ reading: WorkerReading?) -> Bool { (reading?.gpu?.uso).map { $0.isFinite && $0 > gpuThreshold } ?? false }
    public static func cpuActive(_ reading: WorkerReading?) -> Bool { (reading?.cpu?.uso).map { $0.isFinite && $0 >= cpuThreshold } ?? false }
}

/// Cor de uma cota, com os limiares da barra do Mac: 95% ou mais é crítico (vermelho), 80% ou mais é alerta (laranja).
public enum QuotaLevel: Equatable, Sendable {
    case normal, warning, critical
    public init(percent: Double?) {
        guard let percent, percent.isFinite else { self = .normal; return }
        self = percent >= 95 ? .critical : percent >= 80 ? .warning : .normal
    }
}

extension QuotaLevel {
    /// Volume: 90% ou mais ocupado é crítico (vermelho), 80% ou mais é alerta (laranja).
    public init(volumePercent percent: Double?) {
        guard let percent, percent.isFinite else { self = .normal; return }
        self = percent >= 90 ? .critical : percent >= 80 ? .warning : .normal
    }
}

/// Textos em pt-BR; leitura ausente vira "—".
public enum WorkerFormat {
    public static let missing = "—"
    static func number(_ value: Double, digits: Int) -> String {
        let f = NumberFormatter()
        f.locale = Locale(identifier: "pt_BR"); f.numberStyle = .decimal
        f.minimumFractionDigits = 0; f.maximumFractionDigits = digits
        return f.string(from: NSNumber(value: value)) ?? missing
    }
    static func valid(_ value: Double?) -> Double? { value.flatMap { $0.isFinite && $0 >= 0 ? $0 : nil } }
    public static func percent(_ v: Double?) -> String { valid(v).map { "\(Int($0.rounded()))%" } ?? missing }
    public static func temperature(_ v: Double?) -> String { valid(v).map { "\(Int($0.rounded()))°" } ?? missing }
    public static func gigabytes(_ v: Double?, digits: Int = 1) -> String { valid(v).map { number($0, digits: $0 >= 100 ? 0 : digits) } ?? missing }
    public static func megabytesAsGB(_ v: Double?) -> String { valid(v).map { $0 < 1024 ? "\(Int($0.rounded())) MB" : number($0 / 1024, digits: 1) + " GB" } ?? missing }
    public static func watts(_ v: Double?) -> String { valid(v).map { number($0, digits: $0 >= 10 ? 0 : 1) + "W" } ?? missing }
    /// Mesmo formato do disco no Windows: uma unidade para o par, "L 1,2 E 0,4 MB/s".
    public static func rates(read: Double?, write: Double?) -> String? {
        guard let read = valid(read), let write = valid(write) else { return nil }
        let mega = max(read, write) >= 1_048_576
        return "L \(rateNumber(read, mega: mega)) E \(rateNumber(write, mega: mega)) \(mega ? "MB/s" : "KB/s")"
    }
    static func rateNumber(_ v: Double, mega: Bool) -> String {
        let scaled = v / (mega ? 1_048_576 : 1024)
        return number(scaled, digits: mega && scaled < 10 ? 1 : 0)
    }
    /// Quantidades de processos de CPU que o rodapé tenta, do máximo a zero (tenta a maior que cabe). Nunca é vazia; máximo negativo vale 0.
    public static func footerProcessCounts(maximum: Int) -> [Int] {
        Array((0...max(0, maximum)).reversed())
    }

    /// Tempo ligado, do maior para o menor par de unidades: "42 min", "5h 12min", "3d 4h".
    public static func uptime(_ v: Double?) -> String {
        guard let s = valid(v).map({ Int($0) }) else { return missing }
        let d = s / 86400, h = s % 86400 / 3600, m = s % 3600 / 60
        if d > 0 { return "\(d)d \(h)h" }
        if h > 0 { return "\(h)h \(m)min" }
        return "\(m) min"
    }
    /// Sessões abertas da conta, à direita da segunda linha: "15 sessões", "1 sessão"; zero ou ausente não mostra nada.
    public static func sessionsText(_ n: Int?) -> String? {
        guard let n, n > 0 else { return nil }
        return n == 1 ? "1 sessão" : "\(n) sessões"
    }
    /// Para o VoiceOver: "15 sessões abertas", "1 sessão aberta".
    public static func sessionsSpoken(_ n: Int?) -> String? {
        guard let n, n > 0 else { return nil }
        return n == 1 ? "1 sessão aberta" : "\(n) sessões abertas"
    }
    public static func count(_ v: Int?) -> String { v.flatMap { $0 >= 0 ? "\($0)" : nil } ?? missing }
    /// VRAM em GB com uma casa, para caber junto dos watts: "1,2/6 GB".
    public static func vram(used: Double?, total: Double?) -> String {
        guard let used = valid(used), let total = valid(total) else { return missing }
        return number(used / 1024, digits: 1) + "/" + number((total / 1024).rounded(), digits: 0) + " GB"
    }
    public static func load(_ v: Double?) -> String { valid(v).map { number($0, digits: 2) } ?? missing }
    public static func fans(_ rpm: [Double]?) -> String {
        let values = (rpm ?? []).compactMap(valid)
        return values.isEmpty ? missing : values.map { "\(Int($0.rounded()))" }.joined(separator: " · ") + " rpm"
    }
    public static func time(_ date: Date?, timeZone: TimeZone = .current) -> String {
        guard let date else { return missing }
        let f = DateFormatter(); f.locale = Locale(identifier: "pt_BR"); f.timeZone = timeZone; f.dateFormat = "HH:mm:ss"
        return f.string(from: date)
    }
    /// Linha do item da fila: "rodando <id>", "<id> · há 12 min" (terminado) ou "<id> · <estado>". Nada no Mac nem sem item.
    /// Com item rodando, o último item é o mesmo: nunca aparecem juntos.
    public static func queueItem(id: String, fila: WorkerReading.Fila?, now: Date) -> String? {
        guard id != WorkersTelemetry.macID, let fila else { return nil }
        if let current = fila.item_atual?.trimmingCharacters(in: .whitespaces), !current.isEmpty { return "rodando \(current)" }
        guard let last = fila.ultimo_item, let item = last.id?.trimmingCharacters(in: .whitespaces), !item.isEmpty else { return nil }
        if let end = valid(last.fim_ts) { return "\(item) · \(age(from: Date(timeIntervalSince1970: end), to: now))" }
        if let state = last.estado?.trimmingCharacters(in: .whitespaces), !state.isEmpty { return "\(item) · \(state)" }
        return item
    }

    /// Linha do desligamento: "mantido até HH:mm" enquanto `manter_ate` está no futuro; senão "desliga às HH:mm".
    /// Com `short`, só "até HH:mm" ou "às HH:mm" (para o cabeçalho). Fora do dia de `now` usa "dd/MM HH:mm" (o `--hoje` mantém até as 03:00 do dia seguinte). Com `next24h` (cabeçalho), um instante nas próximas 24 h mostra só HH:mm, sem dd/MM. Sem `desliga_em`, nada.
    public static func shutdown(id: String, fila: WorkerReading.Fila?, now: Date, timeZone: TimeZone = .current, short: Bool = false, next24h: Bool = false) -> String? {
        guard id != WorkersTelemetry.macID, let fila else { return nil }
        var calendar = Calendar(identifier: .gregorian); calendar.timeZone = timeZone
        func sameDay(_ ts: Double) -> Bool {
            calendar.isDate(Date(timeIntervalSince1970: ts), inSameDayAs: now) || (next24h && ts >= now.timeIntervalSince1970 && ts - now.timeIntervalSince1970 <= 86400)
        }
        func clock(_ ts: Double) -> String {
            let f = DateFormatter(); f.locale = Locale(identifier: "pt_BR"); f.timeZone = timeZone
            f.dateFormat = sameDay(ts) ? "HH:mm" : "dd/MM HH:mm"
            return f.string(from: Date(timeIntervalSince1970: ts))
        }
        if let keep = valid(fila.manter_ate), keep > now.timeIntervalSince1970 { return "\(short ? "" : "mantido ")até \(clock(keep))" }
        if let off = valid(fila.desliga_em) { return "\(short ? "" : "desliga ")\(sameDay(off) ? "às" : "em") \(clock(off))" }
        return nil
    }

    /// Leitura de cota com `lido` há mais de 30 min (ou nunca lida) aparece esmaecida.
    public static let aiStaleAfter: TimeInterval = 1800
    public static func aiStale(_ account: WorkerReading.Account, now: Date) -> Bool {
        guard let lido = valid(account.lido) else { return true }
        return now.timeIntervalSince1970 - lido > aiStaleAfter
    }

    /// Tempo até a renovação, o mesmo texto da barra do Mac (`QuotaBarPresentation.remainingTime` delega para cá).
    /// Compacto: "45m", "3h", "2d"; detalhado: "1h14m", "1d4h". Duração inválida dá nil.
    public static func remaining(seconds: Double, detailed: Bool = false) -> String? {
        guard seconds.isFinite, seconds < Double(Int.max) else { return nil }
        if seconds <= 0 { return "0m" }
        if seconds < 60 { return "<1m" }
        let minutes = Int(seconds / 60)
        if minutes >= 1440 { return "\(minutes / 1440)d" + (detailed ? "\((minutes % 1440) / 60)h" : "") }
        if minutes >= 60 { return "\(minutes / 60)h" + (detailed ? "\(minutes % 60)m" : "") }
        return "\(minutes)m"
    }
    public static func remaining(reset: Double?, now: Date, detailed: Bool = false) -> String? {
        valid(reset).flatMap { remaining(seconds: $0 - now.timeIntervalSince1970, detailed: detailed) }
    }

    /// Percentual de cota como na barra (`IndicatorReading.percent` delega para cá): "<1%" acima de zero e "99%" abaixo de 100.
    public static func quotaPercent(_ value: Double?) -> String {
        guard let value, value.isFinite, value >= 0, value < Double(Int.max) else { return missing }
        if value > 0 && value < 1 { return "<1%" }
        if value > 99 && value < 100 { return "99%" }
        return "\(Int(value.rounded()))%"
    }

    /// Rótulo curto da janela pelo id canônico; id desconhecido usa o nome.
    public static func windowLabel(_ w: WorkerReading.QuotaWindow) -> String {
        switch w.id?.lowercased() {
        case "session", "five_hour": return "5h"
        case "weekly", "weekly_all", "seven_day": return "sem"
        case "credits": return "créd"
        case "bonus": return "bônus"
        case "primary": return "princ"
        case "secondary": return "sec"
        default:
            let name = (w.nome ?? w.id ?? missing).lowercased()
            if name.hasPrefix("sess") { return "5h" }
            if name.hasPrefix("seman") || name.hasPrefix("week") { return "sem" }
            return String(name.prefix(6))
        }
    }

    /// Janela de conta, como as da barra: sessão (ou principal) primeiro, semanal (ou secundária) depois.
    private static func accountSlot(_ w: WorkerReading.QuotaWindow) -> Int? {
        switch windowLabel(w) {
        case "5h", "princ": return 0
        case "sem", "sec": return 1
        case let label where w.id == nil && label.hasPrefix("princ"): return 0
        case let label where w.id == nil && label.hasPrefix("secund"): return 1
        default: return nil
        }
    }

    /// Um limite da conta: texto ("28%·1h14m") e nível de cor da barra.
    public struct AIQuota: Equatable, Sendable {
        public var text: String
        public var level: QuotaLevel
        /// Texto para o VoiceOver (por extenso: "créditos 6%·8d10h"); igual a `text` quando não há abreviação.
        public var spoken: String
        public init(text: String, level: QuotaLevel, spoken: String? = nil) { self.text = text; self.level = level; self.spoken = spoken ?? text }
    }

    /// Limites de uma conta no formato da barra do Mac: % usado e tempo detalhado até o reset, sem rótulo ("28%·1h14m").
    /// Com janelas de conta (sessão e semanal), só elas aparecem, sessão primeiro; sem a de sessão, só a semanal.
    /// Sem janela de conta (créditos e bônus do Kiro, janela desconhecida), as duas primeiras levam o rótulo curto ("bônus 30%"); a de
    /// créditos não leva rótulo ("6%·8d10h"), mas o VoiceOver diz "créditos".
    public static func aiQuotas(_ account: WorkerReading.Account, now: Date) -> [AIQuota] {
        func quota(_ w: WorkerReading.QuotaWindow, label: String?) -> AIQuota {
            let time = remaining(reset: w.reset, now: now, detailed: true).map { "·\($0)" } ?? ""
            let value = quotaPercent(w.uso) + time
            let isCredits = w.id?.lowercased() == "credits"
            let shown = isCredits ? nil : label
            return AIQuota(text: (shown.map { "\($0) " } ?? "") + value, level: QuotaLevel(percent: w.uso),
                           spoken: ((isCredits ? "créditos" : label).map { "\($0) " } ?? "") + value)
        }
        // A cota de um modelo nunca ocupa o lugar da geral: ela tem a sua linha (`aiModelQuota`).
        let own = account.accountWindows
        var slots: [Int: WorkerReading.QuotaWindow] = [:]
        for w in own { if let slot = accountSlot(w), slots[slot] == nil { slots[slot] = w } }
        if !slots.isEmpty { return slots.keys.sorted().compactMap { slots[$0] }.map { quota($0, label: nil) } }
        return own.prefix(2).map { quota($0, label: windowLabel($0)) }
    }

    /// Cota do modelo de maior uso da conta, como "fable 17%·17h28m"; nil sem janela de modelo com uso. Empate pelo id.
    public static func aiModelQuota(_ account: WorkerReading.Account, now: Date) -> AIQuota? {
        let ranked = account.modelWindows.filter { $0.uso != nil }
            .sorted { ($0.uso ?? 0, $1.id ?? "") > ($1.uso ?? 0, $0.id ?? "") }
        guard let w = ranked.first else { return nil }
        let time = remaining(reset: w.reset, now: now, detailed: true).map { "·\($0)" } ?? ""
        return AIQuota(text: "\(WorkerReading.Account.modelLabel(w)) \(quotaPercent(w.uso))\(time)", level: QuotaLevel(percent: w.uso))
    }

    /// Os limites da conta para o VoiceOver, separados por vírgula ("créditos 6%·8d10h, bônus 30%·4d").
    public static func aiQuotasSpoken(_ account: WorkerReading.Account, now: Date) -> String {
        aiQuotas(account, now: now).map(\.spoken).joined(separator: ", ")
    }

    /// Linha dos limites em texto: "28%·1h14m  100%·1d4h". Sem janelas, "—".
    public static func aiWindows(_ account: WorkerReading.Account, now: Date) -> String {
        let parts = aiQuotas(account, now: now).map(\.text)
        return parts.isEmpty ? missing : parts.joined(separator: "  ")
    }

    /// Nome do cliente para a linha da conta.
    public static func aiClient(_ id: String?) -> String {
        switch id {
        case "claude": return "Claude"
        case "codex": return "Codex"
        case "kiro": return "Kiro"
        case "antigravity": return "Antigravity"
        default: return id ?? missing
        }
    }

    /// Tempo desde a leitura, para o cartão desatualizado.
    public static func age(from date: Date?, to now: Date) -> String {
        guard let date else { return "sem leitura" }
        let s = max(0, Int(now.timeIntervalSince(date)))
        if s < 120 { return "há \(s) s" }
        if s < 7200 { return "há \(s / 60) min" }
        if s < 172800 { return "há \(s / 3600) h" }
        return "há \(s / 86400) d"
    }
}
