import Foundation

extension WorkerReading {
    /// A leitura traz GPU com algum valor. Há máquina que publica o objeto `gpu` com tudo nulo: para o cartão, é sem GPU.
    public var hasGPU: Bool {
        guard let gpu else { return false }
        return [gpu.uso, gpu.temp, gpu.vram_mb, gpu.vram_total_mb, gpu.watts].contains { $0 != nil }
    }
    /// Servidor de arquivos: publica `volumes` e não tem GPU nem contas de IA na leitura. O cartão dele tem a seção Volumes e a
    /// linha "E/S". Outra máquina com `volumes` (um PC com vários discos) mostra o disco em duas linhas, SO e DATA. Volume com
    /// `sistema: true` é disco de PC: a máquina nunca é servidor de arquivos, mesmo sem GPU e sem contas na leitura.
    public var isFileServer: Bool {
        guard let volumes else { return false }
        return !hasGPU && (ia?.contas ?? []).isEmpty && !volumes.contains { $0.sistema == true }
    }
    /// Volumes de uma máquina que não é servidor de arquivos; nil nas demais.
    public var pcVolumes: [Volume]? { isFileServer ? nil : volumes }
}

/// Disco de um PC com vários volumes: duas linhas no lugar da linha "SSD".
///
///     SO    16%  41°  35 GB livre
///     DATA  0%   28°  3,5 TB livre
///
/// Lógica pura; a view só desenha. Valor ausente fica de fora da linha: nunca é inventado.
public enum PCDisks {
    public struct Row: Equatable, Sendable {
        public var label: String
        public var accessibilityLabel: String
        /// Atividade e temperatura já formatadas ("16%", "41°"); só as que existem.
        public var values: [String]
        /// "35 GB livre" ou, com um volume de dados cheio, "F: 40 GB livre"; nil sem o espaço na leitura.
        public var free: String?
        /// Laranja a partir de 80% de ocupação, vermelho a partir de 90% (só no espaço livre).
        public var level: QuotaLevel
        /// "L 1,2 E 0,4 MB/s", só quando há as duas taxas; a view o mostra se sobrar largura.
        public var rates: String?
        /// Sem nenhum valor: a linha não aparece (nem no VoiceOver).
        public var isEmpty: Bool { values.isEmpty && free == nil && rates == nil }
    }

    public struct Rows: Equatable, Sendable {
        public var system: Row
        public var data: Row
        /// Cartão compacto: só a linha SO. Com um volume de dados a 80% ou mais, vale o mais cheio de todos, com o nome.
        public var compact: Row
        /// Uma linha por volume, em ordem de letra (rótulo "C:"), com a cor pela ocupação de cada um.
        public var perVolume: [Row]
    }

    /// Nil com menos de dois volumes (a linha "SSD" continua, com o espaço do volume único) e no servidor de arquivos.
    public static func rows(_ r: WorkerReading) -> Rows? {
        guard let volumes = r.pcVolumes, volumes.count > 1 else { return nil }
        let systemIndex = volumes.firstIndex { $0.sistema == true } ?? 0
        let system = volumes[systemIndex]
        let data = volumes.enumerated().filter { $0.offset != systemIndex }.map(\.element)

        func temperature(_ v: WorkerReading.Volume) -> Double? {
            guard let id = v.disco else { return nil }
            return (r.discos ?? []).first { $0.id == id }?.temp
        }
        func free(_ v: WorkerReading.Volume, named: Bool) -> String? {
            WorkerFormat.valid(v.livre_gb).map { (named ? "\(v.nome) " : "") + WorkerFormat.volumeSize($0) + " livre" }
        }
        func values(active: Double?, temp: Double?) -> [String] {
            [active.map { WorkerFormat.percent($0) }, temp.map { WorkerFormat.temperature($0) }].compactMap { $0 }
        }
        func rate(_ v: WorkerReading.Volume) -> (Double, Double)? {
            guard let read = WorkerFormat.valid(v.leitura_bs), let write = WorkerFormat.valid(v.escrita_bs) else { return nil }
            return (read, write)
        }
        func fullest(_ list: [WorkerReading.Volume]) -> WorkerReading.Volume? {
            list.enumerated().max { a, b in
                let (x, y) = (a.element.usedPercent ?? -1, b.element.usedPercent ?? -1)
                return x != y ? x < y : a.offset > b.offset
            }?.element
        }
        func isFull(_ v: WorkerReading.Volume) -> Bool { (v.usedPercent ?? 0) >= 80 }

        // SO: o `ativo` do volume ou, sem ele, o do disco inteiro (`ssd`); idem a temperatura e as taxas.
        let sysRate = rate(system).map { WorkerFormat.rates(read: $0.0, write: $0.1) } ?? WorkerFormat.rates(read: r.ssd?.leitura_bs, write: r.ssd?.escrita_bs)
        func systemRow(freeText: String?, level: QuotaLevel) -> Row {
            Row(label: "SO", accessibilityLabel: "Disco do sistema",
                values: values(active: WorkerFormat.valid(system.ativo) ?? WorkerFormat.valid(r.ssd?.ativo), temp: temperature(system) ?? WorkerFormat.valid(r.ssd?.temp)),
                free: freeText, level: level, rates: sysRate)
        }
        let sysLevel = QuotaLevel(volumePercent: system.usedPercent)
        let sysRow = systemRow(freeText: free(system, named: false), level: sysLevel)

        // DATA: maior atividade, maior temperatura e soma do espaço; com volume cheio, só o mais cheio, com o nome.
        let dataFree: String?, dataLevel: QuotaLevel
        if let top = fullest(data), isFull(top) {
            dataFree = free(top, named: true); dataLevel = QuotaLevel(volumePercent: top.usedPercent)
        } else {
            let frees = data.compactMap { WorkerFormat.valid($0.livre_gb) }
            dataFree = frees.isEmpty ? nil : WorkerFormat.volumeSize(frees.reduce(0, +)) + " livre"; dataLevel = .normal
        }
        let rated = data.compactMap(rate)
        let dataRates = rated.isEmpty ? nil : WorkerFormat.rates(read: rated.map(\.0).reduce(0, +), write: rated.map(\.1).reduce(0, +))
        let dataRow = Row(label: "DATA", accessibilityLabel: "Discos de dados",
                          values: values(active: data.compactMap { WorkerFormat.valid($0.ativo) }.max(), temp: data.compactMap(temperature).compactMap { WorkerFormat.valid($0) }.max()),
                          free: dataFree, level: dataLevel, rates: dataRates)

        // Compacto: o volume de dados cheio vale o mais cheio de todos.
        var compact = sysRow
        if let top = fullest(data), isFull(top), let all = fullest(volumes) {
            compact = systemRow(freeText: free(all, named: true), level: QuotaLevel(volumePercent: all.usedPercent))
        }

        // Uma linha por volume: o do sistema herda do disco inteiro o que o volume não traz; os demais não inventam valor.
        let perVolume = volumes.enumerated().sorted { a, b in
            let (x, y) = (a.element.nome.uppercased(), b.element.nome.uppercased())
            return x != y ? x < y : a.offset < b.offset
        }.map { entry -> Row in
            let v = entry.element, isSystem = entry.offset == systemIndex
            let own = rate(v).map { WorkerFormat.rates(read: $0.0, write: $0.1) }
            return Row(label: v.nome, accessibilityLabel: "Volume \(v.nome)",
                       values: values(active: WorkerFormat.valid(v.ativo) ?? (isSystem ? WorkerFormat.valid(r.ssd?.ativo) : nil),
                                      temp: temperature(v) ?? (isSystem ? WorkerFormat.valid(r.ssd?.temp) : nil)),
                       free: free(v, named: false), level: QuotaLevel(volumePercent: v.usedPercent), rates: own ?? (isSystem ? sysRate : nil))
        }
        return Rows(system: sysRow, data: dataRow, compact: compact, perVolume: perVolume)
    }

    /// O que as linhas mostram, para a assinatura de recarga. Leitura velha não leva cor.
    public static func signature(_ r: WorkerReading, stale: Bool) -> String {
        guard let rows = rows(r) else { return "-" }
        return (([rows.system, rows.data, rows.compact] + rows.perVolume).filter { !$0.isEmpty }).map {
            "\($0.label)=\($0.values.joined(separator: ","))|\($0.free ?? "-")|\(stale ? "-" : "\($0.level)")|\($0.rates ?? "-")"
        }.joined(separator: ";")
    }
}
