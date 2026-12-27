import Foundation

/// Widget "Uso por usuário": lógica pura (seleção da máquina, tabela por pessoa, histórico da última hora, escalas e
/// degradação por altura). A extensão só desenha o que sai daqui.
public enum UsersWidget {
    public static let widgetKind = "usuarios-uso"
    /// Janela do gráfico.
    public static let window: TimeInterval = 3600
}

extension WorkerReading {
    /// Leitura sem nenhum campo, para a view desenhar "—" quando a máquina não tem leitura.
    public static var empty: WorkerReading { WorkerReading() }
}

// MARK: seleção da máquina

public enum UsersSelection {
    /// Máquinas que publicam `usuarios`, na ordem automática (o Mac primeiro, depois os workers por nome).
    public static func publishers(_ workers: [WorkerSnapshot]) -> [WorkerSnapshot] {
        workers.filter { $0.reading?.usuarios != nil }.sorted { WorkersLayout.rank($0) < WorkersLayout.rank($1) }
    }

    /// A máquina escolhida no widget, se existe na pasta e não é uma que publica outra coisa; sem escolha (ou escolha que saiu da
    /// pasta, ou que passou a não publicar `usuarios`), a primeira que publica. Nenhuma publica: nil. Máquina escolhida sem
    /// leitura (desconectada desde sempre) continua escolhida: o widget mostra o estado dela. Apelido do PC vale aqui também.
    public static func resolve(_ workers: [WorkerSnapshot], config: WidgetLayoutConfig, choice: String?) -> WorkerSnapshot? {
        func decorated(_ w: WorkerSnapshot) -> WorkerSnapshot {
            var w = w; w.nickname = config.apelidos[w.id]; w.hiddenAccounts = config.hiddenAccounts(of: w.id); return w
        }
        if let choice, let chosen = workers.first(where: { $0.id == choice }), chosen.reading == nil || chosen.reading?.usuarios != nil {
            return decorated(chosen)
        }
        return publishers(workers).first.map(decorated)
    }

    /// Opções do "Editar widget": só as que publicam, com o apelido quando houver.
    public static func options(_ workers: [WorkerSnapshot], config: WidgetLayoutConfig) -> [(id: String, name: String)] {
        publishers(workers).map { w in var w = w; w.nickname = config.apelidos[w.id]; return (id: w.id, name: w.displayName) }
    }
}

// MARK: horários de atividade

/// Horários de última atividade da pessoa: validação e texto. Fuso e calendário são os do Mac (`Calendar.current`); "hoje" e "ontem"
/// saem da data de referência (a da entrada da linha do tempo), não do instante da leitura.
public enum UserActivity {
    /// Horário mais de 5 min à frente do instante da entrada é erro de relógio: vira ausente.
    public static let futureTolerance: TimeInterval = 300

    public static func valid(_ epoch: Double?, now: Date) -> Date? {
        guard let epoch, epoch.isFinite, epoch > 0 else { return nil }
        let date = Date(timeIntervalSince1970: epoch)
        return date.timeIntervalSince(now) > futureTolerance ? nil : date
    }

    private enum Day { case today, yesterday, other }
    private static func day(_ date: Date, reference: Date, calendar: Calendar) -> Day {
        if calendar.isDate(date, inSameDayAs: reference) { return .today }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: reference), calendar.isDate(date, inSameDayAs: yesterday) { return .yesterday }
        return .other
    }
    private static func two(_ n: Int) -> String { n < 10 ? "0\(n)" : "\(n)" }

    /// "20:17", "ontem 20:17", "17/12 17:45"; ausente "—".
    public static func clock(_ date: Date?, reference: Date, calendar: Calendar = .current) -> String {
        guard let date else { return WorkerFormat.missing }
        let c = calendar.dateComponents([.day, .month, .hour, .minute], from: date)
        let time = "\(two(c.hour ?? 0)):\(two(c.minute ?? 0))"
        switch day(date, reference: reference, calendar: calendar) {
        case .today: return time
        case .yesterday: return "ontem " + time
        case .other: return "\(two(c.day ?? 0))/\(two(c.month ?? 0)) " + time
        }
    }

    /// Para o VoiceOver: "às 20 e 17 de hoje", "às 20 e 17 de ontem", "em 17 de dezembro às 17 e 45"; ausente "não informado".
    public static func spoken(_ date: Date?, reference: Date, calendar: Calendar = .current) -> String {
        guard let date else { return "não informado" }
        let c = calendar.dateComponents([.day, .month, .hour, .minute], from: date)
        let hour = c.hour ?? 0, minute = c.minute ?? 0
        let time = minute == 0 ? (hour == 1 ? "à 1 hora" : "às \(hour) horas") : "às \(hour) e \(minute)"
        switch day(date, reference: reference, calendar: calendar) {
        case .today: return time + " de hoje"
        case .yesterday: return time + " de ontem"
        case .other:
            let months = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"]
            let month = months.indices.contains((c.month ?? 1) - 1) ? months[(c.month ?? 1) - 1] : ""
            return "em \(c.day ?? 1) de \(month) " + time
        }
    }

    /// Próxima virada do dia depois de `date`: a entrada da linha do tempo em que "hoje" e "ontem" mudam.
    public static func nextDayStart(after date: Date, calendar: Calendar = .current) -> Date? {
        calendar.date(byAdding: .day, value: 1, to: calendar.startOfDay(for: date))
    }
}

// MARK: tabela por pessoa

/// Cores fixas por pessoa. O índice vem do nome, em ordem alfabética entre as pessoas da leitura (não da posição na tabela).
public enum UserPalette {
    public static let light = ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#ec4647"]
    public static let dark = ["#338ced", "#e76624", "#00a888", "#d28e05", "#e24d8b", "#0aac23", "#eb6263"]
    /// Da oitava pessoa em diante, e para contêineres e sistema.
    public static let neutralLight = "#8e8e93", neutralDark = "#98989d"
    /// Cor da CPU no gráfico: violeta, que não se repete nas pessoas.
    public static let chartLight = "#6c4fd6", chartDark = "#9a86f2"

    public static func hex(index: Int?, dark isDark: Bool) -> String {
        let list = isDark ? dark : light
        guard let index, list.indices.contains(index) else { return isDark ? neutralDark : neutralLight }
        return list[index]
    }
}

public enum UserTable {
    /// Coluna do disco: sem espaço medido (como sem os campos), espaço em uso ou espaço livre.
    public enum Space: Equatable, Sendable {
        case none, used, free
        /// Cabeçalho da coluna das pessoas paradas.
        public var parkedTitle: String { self == .free ? "Livre" : "Em uso" }
    }
    /// Medição de espaço com mais que isto, em relação ao instante da entrada, é descartada.
    public static let spaceMaxAge: TimeInterval = 72 * 3600

    public struct Row: Equatable, Sendable {
        public var name: String
        /// Contêineres e sistema ("Da máquina").
        public var isMachine: Bool
        /// Índice de cor da pessoa; nil na linha da máquina e na pessoa sem cor guardada (neutra).
        public var colorIndex: Int?
        /// Valores já filtrados pelos mínimos de `UserRanking`: nil é "—".
        public var cpu: Double?, memoryMB: Double?, disk: Double?
        /// Ambiente parado: sem números, "parado" no lugar deles.
        public var isParked = false
        /// Última mensagem da pessoa e último trabalho de agente dela (já validados contra o instante da leitura); nil é "—".
        public var prompt: Date?, agent: Date?
        /// Há um turno de agente aberto agora.
        public var agentRunning = false
        /// A pessoa `fixo`: sempre a primeira linha do widget "Uso por usuário".
        public var isPinned = false
        /// Espaço ocupado e cota, em bytes, já filtrados pela idade da medição. Só o widget "Uso por usuário" os preenche.
        public var spaceUsed: Double?, spaceQuota: Double?
        /// O número que a coluna mostra: o espaço em uso ou o livre.
        public func space(_ space: Space) -> Double? {
            switch space {
            case .none: return nil
            case .used: return spaceUsed
            case .free: return spaceUsed.flatMap { used in spaceQuota.map { max(0, $0 - used) } }
            }
        }
        public func spaceText(_ space: Space) -> String { WorkerFormat.userSpace(self.space(space)) }
        /// Fração usada da cota (0...1); nil sem cota.
        public var quotaFraction: Double? { spaceUsed.flatMap { used in spaceQuota.map { min(1, used / $0) } } }
        private func spokenSpace(_ space: Space) -> String {
            guard let value = self.space(space) else { return "espaço não informado" }
            let text = WorkerFormat.userSpace(value)
            guard space == .free else { return text + " em uso" }
            return text + " livres de " + WorkerFormat.userSpace(spaceQuota, short: true)
        }
        public func value(_ metric: UserRanking.Metric) -> Double? {
            switch metric { case .cpu: return cpu; case .memory: return memoryMB; case .disk: return disk }
        }
        public func text(_ metric: UserRanking.Metric) -> String {
            value(metric).map { UserRanking.text($0, metric) } ?? WorkerFormat.missing
        }
        public var accessibilityLabel: String { accessibilityLabel(space: .none) }
        private func accessibilityLabel(space: Space) -> String {
            if isParked { return "\(name), ambiente parado" }
            let disk = space == .none ? "disco \(text(.disk))" : "disco: \(spokenSpace(space)), \(text(.disk))"
            return "\(name), CPU \(text(.cpu)), memória \(text(.memory)), \(disk)"
        }
        /// Segunda linha da pessoa ativa: "prompt 20:17 · agente 20:21" ou "prompt 20:17 · agente rodando".
        /// `compact` abrevia os rótulos ("p 20:17 · a 20:21") para quando a coluna do nome não comporta a forma inteira.
        public func activityLine(reference: Date, calendar: Calendar = .current, compact: Bool = false) -> String {
            (compact ? "p " : "prompt ") + "\(UserActivity.clock(prompt, reference: reference, calendar: calendar)) · " + (compact ? "a " : "agente ")
                + (agentRunning ? "rodando" : UserActivity.clock(agent, reference: reference, calendar: calendar))
        }
        /// Coluna "Agente até" da pessoa parada: "rodando" ou o horário.
        public func agentText(reference: Date, calendar: Calendar = .current) -> String {
            agentRunning ? "rodando" : UserActivity.clock(agent, reference: reference, calendar: calendar)
        }
        /// Fala do VoiceOver com os horários: "último prompt às 20 e 17 de hoje, agente até às 20 e 21 de hoje" ou "agente rodando".
        public func accessibilityLabel(activity: Bool, reference: Date, calendar: Calendar = .current, space: Space = .none) -> String {
            // Na parada, o espaço vai depois dos horários.
            let parkedSpace = isParked && space != .none ? ", disco: \(spokenSpace(space))" : ""
            guard activity else { return accessibilityLabel(space: space) + parkedSpace }
            let times = "último prompt " + UserActivity.spoken(prompt, reference: reference, calendar: calendar) + ", "
                + (agentRunning ? "agente rodando" : "agente até " + UserActivity.spoken(agent, reference: reference, calendar: calendar))
            if isParked { return "\(name), ambiente parado, \(times)" + parkedSpace }
            return accessibilityLabel(space: space) + ", " + times
        }
    }

    /// Linha "mais N": a soma de quem saiu da tabela. Soma só de valores presentes; sem nenhum, continua ausente.
    public struct More: Equatable, Sendable {
        public var count: Int
        public var cpu: Double?, memoryMB: Double?, disk: Double?
        /// Soma do espaço em uso (ou do livre, conforme a coluna) de quem saiu.
        public var space: Double?
        public func value(_ metric: UserRanking.Metric) -> Double? {
            switch metric { case .cpu: return cpu; case .memory: return memoryMB; case .disk: return disk }
        }
        public func text(_ metric: UserRanking.Metric) -> String { value(metric).map { UserRanking.text($0, metric) } ?? WorkerFormat.missing }
        public var title: String { "mais \(count)" }
        public var spaceText: String { WorkerFormat.userSpace(space) }
        public var accessibilityLabel: String { accessibilityLabel(space: .none) }
        public func accessibilityLabel(space column: Space) -> String {
            let disk = column == .none ? "disco \(text(.disk))" : "disco: " + (space == nil ? "espaço não informado" : spaceText + (column == .free ? " livres" : " em uso"))
            return "mais \(count) pessoas, CPU \(text(.cpu)), memória \(text(.memory)), \(disk)"
        }
    }

    public struct Model: Equatable, Sendable {
        /// Uma linha por pessoa ativa, da que mais usa para a que menos usa.
        public var people: [Row]
        /// Pessoas com o ambiente parado, em ordem alfabética: depois das ativas, sem números.
        public var paused: [Row] = []
        /// A pessoa `fixo` (só na ordem `.alphabetical`), mesmo parada; fica fora de `people` e `paused`.
        public var pinned: Row?
        /// A leitura traz horários de atividade de alguma pessoa: o widget mostra as duas datas. Sem eles, desenha como antes.
        public var hasActivity = false
        /// Situação da coluna do disco, pela leitura inteira (não pela página): "livre" só quando toda pessoa com espaço tem cota.
        public var space: Space {
            let measured = allPeople.filter { $0.spaceUsed != nil }
            return measured.isEmpty ? .none : (measured.allSatisfy { $0.spaceQuota != nil } ? .free : .used)
        }
        /// Fixa, ativas e depois paradas: o que o widget "Uso por usuário" pagina.
        public var allPeople: [Row] { (pinned.map { [$0] } ?? []) + people + paused }
        /// Contêineres e sistema, depois das pessoas.
        public var machine: [Row]
        /// Maior valor de cada coluna, entre pessoas e linhas da máquina (base das barras finas).
        public var maxCPU: Double, maxMemory: Double, maxDisk: Double
        public func maximum(_ metric: UserRanking.Metric) -> Double {
            switch metric { case .cpu: return maxCPU; case .memory: return maxMemory; case .disk: return maxDisk }
        }
        /// Fração (0...1) do valor da linha em relação ao maior da coluna; nil sem valor.
        public func fraction(_ value: Double?, _ metric: UserRanking.Metric) -> Double? {
            guard let value, maximum(metric) > 0 else { return nil }
            return min(1, max(0, value / maximum(metric)))
        }
    }

    /// Ordem das pessoas. `usage` é a do cartão do Workers (a de maior uso primeiro, que precisa do corte "mais N");
    /// `alphabetical` é a do widget "Uso por usuário": a pessoa `fixo`, as ativas e as paradas, cada grupo em ordem alfabética.
    public enum Order: Sendable { case usage, alphabetical }

    /// Monta a tabela da leitura.
    /// - Entra a pessoa com ao menos um valor acima dos mínimos; quem só tem "—" não ganha linha (exceto a `fixo`).
    /// - A cor vem de `colors` (`UserColorBook`, nome → índice, gravado pelo app); sem cor guardada, a pessoa é neutra.
    /// - `usage`: soma das frações da máquina, CPU/100 + memória/RAM total, da maior para a menor; empate pelo nome. Sem o total
    ///   de RAM na leitura, a fração da memória usa a soma da memória de todos os itens. As paradas vêm depois, em ordem alfabética.
    /// - `alphabetical`: ver `Order`. A `fixo` é a primeira pessoa com `fixo: true` e só vale nesta ordem.
    /// - `now` é o instante da entrada: horário de atividade mais de 5 min à frente dele é descartado.
    public static func make(_ reading: WorkerReading, colors: [String: Int] = [:], order: Order = .usage, now: Date = Date()) -> Model {
        let items = reading.usuarios?.itens ?? []
        let indexed = Array(items.enumerated()).filter { !$0.element.isSecondary }
        func activity(_ r: Row, _ u: WorkerReading.UserUsage) -> Row {
            var r = r
            r.prompt = UserActivity.valid(u.prompt_ts, now: now); r.agent = UserActivity.valid(u.agente_ts, now: now)
            r.agentRunning = u.agente_rodando == true
            return r
        }
        // O espaço é só do widget "Uso por usuário" (`.alphabetical`) e não decide quem entra na lista.
        func space(_ r: Row, _ u: WorkerReading.UserUsage) -> Row {
            guard order == .alphabetical, let used = u.disco_usado else { return r }
            if let ts = u.disco_ts {
                let age = now.timeIntervalSince1970 - Double(ts)
                if age > spaceMaxAge || age < -UserActivity.futureTolerance { return r }
            }
            var r = r
            r.spaceUsed = Double(used); r.spaceQuota = u.disco_cota.map(Double.init)
            return r
        }
        func row(_ u: WorkerReading.UserUsage, machine: Bool, force: Bool = false) -> Row? {
            let r = Row(name: u.nome, isMachine: machine, colorIndex: machine ? nil : colors[u.nome],
                        cpu: UserRanking.value(u, .cpu), memoryMB: UserRanking.value(u, .memory), disk: UserRanking.value(u, .disk))
            return force || r.cpu != nil || r.memoryMB != nil || r.disk != nil ? activity(machine ? r : space(r, u), u) : nil
        }
        func parkedRow(_ u: WorkerReading.UserUsage) -> Row {
            activity(space(Row(name: u.nome, isMachine: false, colorIndex: colors[u.nome], cpu: nil, memoryMB: nil, disk: nil, isParked: true), u), u)
        }
        let totalMB = WorkerFormat.valid(reading.ram?.displayTotal).flatMap { $0 > 0 ? $0 * 1024 : nil }
            ?? items.compactMap { WorkerFormat.valid($0.ram_mb) }.reduce(0, +)
        func weight(_ r: Row) -> Double { (r.cpu ?? 0) / 100 + (totalMB > 0 ? (r.memoryMB ?? 0) / totalMB : 0) }
        let pinnedIndex = order == .alphabetical ? indexed.first { $0.element.fixo == true }?.offset : nil
        let rest = indexed.filter { $0.offset != pinnedIndex }.map(\.element)
        let pinned = pinnedIndex.map { i -> Row in
            var r = items[i].isParked ? parkedRow(items[i]) : (row(items[i], machine: false, force: true) ?? parkedRow(items[i]))
            r.isPinned = true
            return r
        }
        var people = rest.filter { !$0.isParked }.compactMap { row($0, machine: false) }
        switch order {
        case .usage: people.sort { a, b in let (x, y) = (weight(a), weight(b)); return x != y ? x > y : nameLess(a.name, b.name) }
        case .alphabetical: people.sort { nameLess($0.name, $1.name) }
        }
        let machine = items.filter(\.isSecondary).compactMap { row($0, machine: true) }.sorted { a, b in
            let (x, y) = (machineRank(a.name, items), machineRank(b.name, items))
            return x != y ? x < y : nameLess(a.name, b.name)
        }
        let paused = rest.filter(\.isParked).map(parkedRow).sorted { nameLess($0.name, $1.name) }
        let all = (pinned.flatMap { $0.isParked ? nil : $0 }.map { [$0] } ?? []) + people + machine
        func maximum(_ m: UserRanking.Metric) -> Double { all.compactMap { $0.value(m) }.max() ?? 0 }
        return Model(people: people, paused: paused, pinned: pinned, hasActivity: indexed.contains { $0.element.hasActivityFields },
                     machine: machine, maxCPU: maximum(.cpu), maxMemory: maximum(.memory), maxDisk: maximum(.disk))
    }

    /// Alfabética sem diferenciar maiúsculas nem acentos ("Álvaro" fica com o "a"); empate no nome exato.
    private static func nameLess(_ a: String, _ b: String) -> Bool {
        let (x, y) = (folded(a), folded(b))
        return x != y ? x < y : a < b
    }
    private static func folded(_ s: String) -> String { s.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: Locale(identifier: "pt_BR")) }
    private static func machineRank(_ name: String, _ items: [WorkerReading.UserUsage]) -> Int {
        switch items.first(where: { $0.nome == name && $0.isSecondary })?.tipo { case "conteineres": return 0; case "sistema": return 1; default: return 2 }
    }

    /// Mostra as `shown` primeiras pessoas e junta as demais em "mais N". Sobrar uma só pessoa não vira "mais 1": a linha ocupa o
    /// mesmo lugar, então a pessoa aparece (`shown` é então aumentado em um).
    public static func collapse(_ people: [Row], shown: Int, space: Space = .none) -> (rows: [Row], more: More?) {
        let k = min(max(0, shown), people.count)
        guard people.count - k >= 2 else { return (people, nil) }
        let rest = people[k...]
        func sum(_ pick: (Row) -> Double?) -> Double? {
            let values = rest.compactMap(pick)
            return values.isEmpty ? nil : values.reduce(0, +)
        }
        return (Array(people[..<k]), More(count: rest.count, cpu: sum(\.cpu), memoryMB: sum(\.memoryMB), disk: sum(\.disk), space: sum { $0.space(space) }))
    }

    /// "3 parados" (ou "1 parado"): a linha do cartão do Workers para as pessoas com o ambiente parado.
    public static func pausedText(_ count: Int) -> String { count == 1 ? "1 parado" : "\(count) parados" }

    public enum Spacing: Equatable, Sendable { case normal, tight }

    /// Como a tabela se degrada quando falta altura, em ordem de preferência: primeiro o espaço entre as linhas diminui, depois
    /// some a barra fina, depois as pessoas de menor uso viram "mais N". O gráfico, "Da máquina" e o rodapé não entram nessa conta.
    public struct Variant: Equatable, Sendable {
        public var spacing: Spacing
        public var bars: Bool
        /// Pessoas com linha própria; as demais, se houver duas ou mais, ficam em "mais N".
        public var shown: Int
        /// Horários de atividade (só valem com `Model.hasActivity`): `full` põe a segunda linha sob as ativas e as colunas
        /// "Último prompt" e "Agente até" nas paradas; `parked` só as colunas das paradas; `none`, como antes ("parado").
        public var times = Times.none
    }

    public enum Times: Equatable, Sendable { case none, parked, full }

    /// `times` é quantas variantes com horários vêm antes das demais: a ordem é `full` com espaço normal, `full` apertado, `parked`
    /// com espaço normal e `parked` apertado (sempre com barra). A prioridade é horários, barra fina e, por último, o número de
    /// pessoas. 0 não traz nenhuma.
    public static func variants(peopleCount n: Int, times: Int = 0) -> [Variant] {
        let n = max(0, n)
        let timed = [Variant(spacing: .normal, bars: true, shown: n, times: .full), Variant(spacing: .tight, bars: true, shown: n, times: .full),
                     Variant(spacing: .normal, bars: true, shown: n, times: .parked), Variant(spacing: .tight, bars: true, shown: n, times: .parked)].prefix(max(0, min(4, times)))
        var list = Array(timed) + [Variant(spacing: .normal, bars: true, shown: n), Variant(spacing: .tight, bars: true, shown: n), Variant(spacing: .tight, bars: false, shown: n)]
        // `shown = n - 1` deixaria "mais 1", que ocupa o mesmo lugar que a pessoa: pula.
        if n >= 2 { list += stride(from: n - 2, through: 0, by: -1).map { Variant(spacing: .tight, bars: false, shown: $0) } }
        return list
    }

    /// Quantas pessoas o cartão do Workers tenta mostrar, da maior para a menor quantidade que cabe: todas e, sem altura, as de
    /// maior uso com as demais em "mais N" (nunca "mais 1"), até uma. Sem pessoa, só `[0]` (a tabela fica com "Da máquina").
    public static func cardShownCounts(peopleCount n: Int) -> [Int] {
        let n = max(0, n)
        guard n >= 2 else { return [n] }
        return [n] + Array(stride(from: n - 2, through: 1, by: -1))
    }

    /// Texto de tudo o que a tabela exibe, para a assinatura de recarga do app (independe da altura).
    public static func signature(_ model: Model) -> String {
        let space = model.space
        // Espaço: o número exibido e a barra da cota. Sem espaço, o texto é o de antes.
        func disk(_ r: Row) -> String {
            guard space != .none, !r.isMachine else { return "" }
            return "|\(space == .free ? "livre" : "uso")|\(r.spaceText(space))|\(r.quotaFraction.map { String(Int(($0 * 100).rounded())) } ?? "-")"
        }
        return ((model.pinned.map { [$0] } ?? []) + model.people + model.paused + model.machine).map { r in
            "\(r.name)/\(r.colorIndex.map(String.init) ?? "m")\(r.isParked ? "/parado" : "")\(r.isPinned ? "/fixo" : "")=" + UserRanking.Metric.allCases.map { r.text($0) }.joined(separator: "|")
                + (model.hasActivity ? "|\(minute(r.prompt))|\(minute(r.agent))|\(r.agentRunning ? "r" : "-")" : "")
                + disk(r)
        }.joined(separator: ",")
    }
    private static func minute(_ d: Date?) -> String { d.map { String(Int($0.timeIntervalSince1970 / 60)) } ?? "-"
    }
}

// MARK: quadros, cabeçalho e rodapé

public struct UsageStats: Equatable, Sendable {
    public var cpu: String, load: String
    public var memory: String, memoryTotal: String
    public var disk: String, diskFree: String

    public static func make(_ r: WorkerReading) -> UsageStats {
        var diskRate = WorkerFormat.missing
        if let read = WorkerFormat.valid(r.ssd?.leitura_bs), let write = WorkerFormat.valid(r.ssd?.escrita_bs) { diskRate = WorkerFormat.userDisk(read + write) }
        let used = WorkerFormat.valid(r.ram?.usada_gb), total = WorkerFormat.valid(r.ram?.displayTotal)
        return UsageStats(
            cpu: WorkerFormat.percent(r.cpu?.uso), load: "load " + WorkerFormat.load(r.cpu?.load1),
            memory: used.map { WorkerFormat.gigabytes($0) + " GB" } ?? WorkerFormat.missing,
            memoryTotal: total.map { "de " + WorkerFormat.gigabytes($0) + " GB" } ?? WorkerFormat.missing,
            disk: diskRate,
            diskFree: WorkerFormat.valid(r.ssd?.livre_gb).map { WorkerFormat.gigabytes($0) + " GB livres" } ?? WorkerFormat.missing)
    }
}

/// Estado da máquina no cabeçalho: mesma regra do cartão do Workers (`WorkerCard.stateColor` e `statusText`).
public struct UsersStatus: Equatable, Sendable {
    public enum Tone: Equatable, Sendable { case ok, stale, waking, connecting, disconnected }
    public var tone: Tone
    public var text: String?
    public var isStale: Bool

    public static func of(_ w: WorkerSnapshot, now: Date) -> UsersStatus {
        let stale = w.isStale(at: now)
        if w.waking && stale { return UsersStatus(tone: .waking, text: "acordando", isStale: true) }
        switch w.connection?.estado {
        case .desconectado: return UsersStatus(tone: .disconnected, text: "desconectado", isStale: true)
        case .conectando: return UsersStatus(tone: .connecting, text: "conectando", isStale: true)
        default: return stale ? UsersStatus(tone: .stale, text: "desatualizado · \(WorkerFormat.age(from: w.receivedAt, to: now))", isStale: true)
                              : UsersStatus(tone: .ok, text: nil, isStale: false)
        }
    }
}

extension UsersWidget {
    /// "ligado 3d 4h", ou nil sem `uptime_s`.
    public static func uptimeText(_ r: WorkerReading) -> String? {
        WorkerFormat.valid(r.uptime_s) == nil ? nil : "ligado " + WorkerFormat.uptime(r.uptime_s)
    }

    /// Tudo o que o widget exibe da máquina, para a assinatura de recarga do app. Vale para qualquer máquina com `usuarios`,
    /// também as que o cartão do Workers não mostra.
    public static func displaySignature(_ w: WorkerSnapshot, now: Date) -> String {
        guard let r = w.reading, r.usuarios != nil else { return "" }
        let s = UsageStats.make(r), status = UsersStatus.of(w, now: now)
        return ["usr", w.id, w.displayName, "\(status.tone)", status.text ?? "-", s.cpu, s.load, s.memory, s.memoryTotal, s.disk, s.diskFree,
                UserRanking.windowText(r.usuarios?.janela_s) ?? "-", WorkerFormat.time(w.sampledAt), uptimeText(r) ?? "-",
                UserTable.signature(UserTable.make(r, colors: w.userColors, order: .alphabetical, now: now))].joined(separator: "\u{1}")
    }
}

// MARK: histórico da última hora

/// Escala de um eixo: o menor degrau que contém os dados.
public enum UsageScale {
    public static let cpuSteps: [Double] = [5, 10, 20, 50, 100]
    public static let memorySteps: [Double] = [1, 2, 4, 8, 16, 32, 64, 128]

    /// Menor degrau que contém `maximum`. Acima do último degrau, o último (a curva é cortada no teto). Sem dado, nil.
    public static func ceiling(for maximum: Double?, steps: [Double]) -> Double? {
        guard let maximum, maximum.isFinite else { return nil }
        return steps.first { maximum <= $0 } ?? steps.last
    }
}

/// Histórico de 30 s do coletor (`<pasta>/<máquina>/AAAA-MM-DD.jsonl`, hora local), reduzido a médias por minuto.
public struct UsageHistory: Equatable, Sendable {
    public struct Point: Equatable, Sendable {
        /// Minuto, em segundos desde a época, arredondado para baixo.
        public var time: TimeInterval
        public var cpu: Double?
        public var ramGB: Double?
    }
    public struct Sample: Equatable, Sendable { public var time: TimeInterval; public var value: Double }

    public var start: Date
    public var end: Date
    public var points: [Point]
    public var isEmpty: Bool { points.isEmpty }

    /// Entre duas médias por minuto consecutivas de uma série, uma falta de mais de 2 min interrompe a curva (não liga os pontos).
    public static let maxGap: TimeInterval = 120

    public enum Series: Sendable { case cpu, memory }

    /// Trechos contínuos da série. Ponto sem valor naquela série não conta: a lacuna que ele deixa interrompe a curva.
    public func segments(_ series: Series) -> [[Sample]] {
        var result: [[Sample]] = []
        var current: [Sample] = []
        for p in points {
            guard let v = series == .cpu ? p.cpu : p.ramGB else { continue }
            if let last = current.last, p.time - last.time > Self.maxGap { result.append(current); current = [] }
            current.append(Sample(time: p.time, value: v))
        }
        if !current.isEmpty { result.append(current) }
        return result
    }

    /// Maior média de CPU por minuto e o minuto em que ocorreu (o primeiro, se houver empate).
    public var peakCPU: Sample? {
        var best: Sample?
        for p in points { if let v = p.cpu, v > (best?.value ?? -1) { best = Sample(time: p.time, value: v) } }
        return best
    }

    public var cpuCeiling: Double? { UsageScale.ceiling(for: points.compactMap(\.cpu).max(), steps: UsageScale.cpuSteps) }
    public var memoryCeiling: Double? { UsageScale.ceiling(for: points.compactMap(\.ramGB).max(), steps: UsageScale.memorySteps) }

    /// Ponto normalizado do gráfico: `x` no tempo da janela (0 = início, 1 = agora), `y` na escala da série (0 = base, 1 = teto).
    public struct Plot: Equatable, Sendable { public var x: Double, y: Double }

    public func plot(_ series: Series) -> [[Plot]] {
        guard let ceiling = series == .cpu ? cpuCeiling : memoryCeiling, ceiling > 0 else { return [] }
        let span = end.timeIntervalSince(start)
        guard span > 0 else { return [] }
        return segments(series).map { $0.map { Plot(x: min(1, max(0, ($0.time - start.timeIntervalSince1970) / span)), y: min(1, max(0, $0.value / ceiling))) } }
    }

    // Textos

    public static func clock(_ date: Date, timeZone: TimeZone = .current) -> String {
        let f = DateFormatter(); f.locale = Locale(identifier: "pt_BR"); f.timeZone = timeZone; f.dateFormat = "HH:mm"
        return f.string(from: date)
    }
    /// Início, meio e "agora".
    public func axisLabels(timeZone: TimeZone = .current) -> [String] {
        [Self.clock(start, timeZone: timeZone), Self.clock(start.addingTimeInterval(end.timeIntervalSince(start) / 2), timeZone: timeZone), "agora"]
    }
    public var cpuLegend: String? { cpuCeiling.map { "CPU, até \(WorkerFormat.number($0, digits: 0))%" } }
    public var memoryLegend: String? { memoryCeiling.map { "Memória, até \(WorkerFormat.number($0, digits: 0)) GB" } }
    /// "pico de CPU 54% às 08:28".
    public func peakText(timeZone: TimeZone = .current) -> String? {
        peakCPU.map { "pico de CPU \(WorkerFormat.percent($0.value)) às \(Self.clock(Date(timeIntervalSince1970: $0.time), timeZone: timeZone))" }
    }
    /// Resumo para o VoiceOver.
    public func summary(timeZone: TimeZone = .current) -> String {
        guard !isEmpty else { return "Máquina, última hora: sem histórico." }
        var parts = ["Máquina, última hora."]
        let cpu = points.compactMap(\.cpu), ram = points.compactMap(\.ramGB)
        if let lo = cpu.min(), let hi = cpu.max() { parts.append("CPU de \(WorkerFormat.percent(lo)) a \(WorkerFormat.percent(hi)).") }
        if let peak = peakText(timeZone: timeZone) { parts.append(peak.prefix(1).uppercased() + peak.dropFirst() + ".") }
        if let lo = ram.min(), let hi = ram.max() { parts.append("Memória de \(WorkerFormat.number(lo, digits: 1)) a \(WorkerFormat.number(hi, digits: 1)) GB.") }
        return parts.joined(separator: " ")
    }

    // MARK: leitura dos arquivos

    /// Leitura mínima de uma linha do histórico; campo ausente ou de tipo trocado vira nil.
    private struct Line: Decodable {
        var ts: Double?, cpu: Double?, ram: Double?
        private enum Keys: String, CodingKey { case ts, cpu, ram }
        private enum CPUKeys: String, CodingKey { case uso }
        private enum RAMKeys: String, CodingKey { case usada_gb }
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: Keys.self)
            ts = (try? c.decodeIfPresent(Double.self, forKey: .ts)) ?? nil
            cpu = (try? c.nestedContainer(keyedBy: CPUKeys.self, forKey: .cpu)).flatMap { (try? $0.decodeIfPresent(Double.self, forKey: .uso)) ?? nil }
            ram = (try? c.nestedContainer(keyedBy: RAMKeys.self, forKey: .ram)).flatMap { (try? $0.decodeIfPresent(Double.self, forKey: .usada_gb)) ?? nil }
        }
    }

    /// Bytes lidos do fim do arquivo na primeira passada (uma linha real pesa cerca de 2 KB: 60 min são ~240 KB); dobra até achar
    /// uma leitura anterior à janela ou chegar ao teto (um dia inteiro passa de 2,5 MB).
    static let firstChunk = 384 * 1024, maxChunk = 4 * 1024 * 1024

    /// Leituras do fim de um arquivo, as que têm `ts` válido. Linha inválida ou pela metade é ignorada: a primeira do bloco
    /// (cortada pelo início da leitura) é descartada, e a última só vale se decodificar.
    static func readTail(_ url: URL, windowStart: TimeInterval, firstChunk: Int = firstChunk, maxChunk: Int = maxChunk) -> [(ts: TimeInterval, cpu: Double?, ram: Double?)] {
        guard let handle = try? FileHandle(forReadingFrom: url) else { return [] }
        defer { try? handle.close() }
        guard let size = try? handle.seekToEnd(), size > 0 else { return [] }
        var length = UInt64(max(1, firstChunk))
        let decoder = JSONDecoder()
        while true {
            let offset = size > length ? size - length : 0
            guard (try? handle.seek(toOffset: offset)) != nil, let data = try? handle.read(upToCount: Int(size - offset)) else { return [] }
            var lines = data.split(separator: 0x0A, omittingEmptySubsequences: true)
            if offset > 0, !lines.isEmpty { lines.removeFirst() }
            let parsed: [(ts: TimeInterval, cpu: Double?, ram: Double?)] = lines.compactMap { line in
                guard let l = try? decoder.decode(Line.self, from: Data(line)), let ts = l.ts, ts.isFinite, ts > 0 else { return nil }
                return (ts, WorkerFormat.valid(l.cpu), WorkerFormat.valid(l.ram))
            }
            let reachedStart = offset == 0 || (parsed.map(\.ts).min() ?? .infinity) <= windowStart
            if reachedStart || length >= UInt64(maxChunk) { return parsed }
            length *= 2
        }
    }

    /// Lê a última hora da máquina e agrupa por minuto, pela média (CPU e memória em separado: ausente não vira zero). Lê o
    /// arquivo de hoje e, se a janela cruza a meia-noite, o de ontem. Sem arquivo nem leitura na janela, `isEmpty`.
    public static func load(worker: String, now: Date, directory: URL = WorkersTelemetry.defaultDirectory, calendar: Calendar = .current, window: TimeInterval = UsersWidget.window) -> UsageHistory {
        let start = now.addingTimeInterval(-window)
        let startTS = start.timeIntervalSince1970, endTS = now.timeIntervalSince1970
        var days = [now]
        if calendar.startOfDay(for: start) < calendar.startOfDay(for: now) { days.insert(start, at: 0) }
        let samples = days.flatMap { readTail(WorkersTelemetry.historyURL(worker: worker, day: $0, directory: directory, calendar: calendar), windowStart: startTS) }
            .filter { $0.ts >= startTS && $0.ts <= endTS }
        var buckets: [Int: (cpu: [Double], ram: [Double])] = [:]
        for s in samples {
            let minute = Int((s.ts / 60).rounded(.down))
            var b = buckets[minute] ?? ([], [])
            if let c = s.cpu { b.cpu.append(c) }
            if let r = s.ram { b.ram.append(r) }
            buckets[minute] = b
        }
        func mean(_ v: [Double]) -> Double? { v.isEmpty ? nil : v.reduce(0, +) / Double(v.count) }
        let points = buckets.sorted { $0.key < $1.key }.compactMap { minute, b -> Point? in
            let (cpu, ram) = (mean(b.cpu), mean(b.ram))
            return cpu == nil && ram == nil ? nil : Point(time: TimeInterval(minute) * 60, cpu: cpu, ramGB: ram)
        }
        return UsageHistory(start: start, end: now, points: points)
    }
}
