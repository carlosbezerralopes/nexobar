import Foundation

/// O que cada linha de métrica do cartão do Workers mostra. Dado ausente não vira "—" no meio da linha: sai dela. A linha
/// inteira sem valor some (ventoinha, GPU, disco); só CPU e RAM ficam sempre, com "—" se faltar tudo, para uma falha de
/// leitura continuar visível. Rotação 0 é valor. Lógica pura: a view só desenha, e a assinatura de recarga usa os mesmos textos.
public enum CardLines {
    private static func present(_ v: Double?, _ format: (Double) -> String) -> String? { WorkerFormat.valid(v).map(format) }
    private static func orMissing(_ values: [String]) -> [String] { values.isEmpty ? [WorkerFormat.missing] : values }

    /// "22%  55°  load 2,1". `withLoad` falso no cartão compacto estreito.
    public static func cpu(_ r: WorkerReading, withLoad: Bool) -> [String] {
        orMissing([present(r.cpu?.uso, { WorkerFormat.percent($0) }), present(r.cpu?.temp, { WorkerFormat.temperature($0) }),
                   withLoad ? present(r.cpu?.load1, { "load \(WorkerFormat.load($0))" }) : nil].compactMap { $0 })
    }

    /// Uso, temperatura e watts que a leitura traz; nil (sem linha) sem GPU, com GPU toda nula ou sem nenhum desses três.
    public static func gpu(_ r: WorkerReading) -> [String]? {
        guard r.hasGPU, let gpu = r.gpu else { return nil }
        let values = [present(gpu.uso, { WorkerFormat.percent($0) }), present(gpu.temp, { WorkerFormat.temperature($0) }),
                      present(gpu.watts, { WorkerFormat.watts($0) })].compactMap { $0 }
        return values.isEmpty ? nil : values
    }

    /// "1,5/8 GB". Sem o uso ou sem o total, sem linha: o total sozinho pareceria uso.
    public static func vram(_ r: WorkerReading) -> String? {
        guard r.hasGPU, let gpu = r.gpu, WorkerFormat.valid(gpu.vram_mb) != nil, WorkerFormat.valid(gpu.vram_total_mb) != nil else { return nil }
        return WorkerFormat.vram(used: gpu.vram_mb, total: gpu.vram_total_mb)
    }

    /// Disco de máquina sem a divisão SO/DATA (um volume ou nenhum): atividade, temperatura e espaço livre; as taxas vão por último e
    /// só aparecem se couberem (`fallback` é a linha sem elas). Nil com a linha toda sem valor.
    public static func ssd(_ r: WorkerReading) -> (values: [String], fallback: [String])? {
        let free = present(r.pcVolumes?.first?.livre_gb ?? r.ssd?.livre_gb, { "\(WorkerFormat.gigabytes($0)) GB livre" })
        return disk(r, extra: free)
    }

    /// "E/S" do servidor de arquivos: atividade, temperatura e taxas (o espaço fica na seção Volumes).
    public static func io(_ r: WorkerReading) -> (values: [String], fallback: [String])? { disk(r, extra: nil) }

    private static func disk(_ r: WorkerReading, extra: String?) -> (values: [String], fallback: [String])? {
        let base = [present(r.ssd?.ativo, { WorkerFormat.percent($0) }), present(r.ssd?.temp, { WorkerFormat.temperature($0) }), extra].compactMap { $0 }
        let all = base + [WorkerFormat.rates(read: r.ssd?.leitura_bs, write: r.ssd?.escrita_bs)].compactMap { $0 }
        return all.isEmpty ? nil : (all, base)
    }

    /// "20/32 GB  swap 0,8 GB". `withSwap` falso no cartão compacto estreito. Sem o uso, a memória sai (o total sozinho
    /// pareceria uso) e sobra o swap ou o "—".
    public static func ram(_ r: WorkerReading, withSwap: Bool) -> [String] {
        let used = present(r.ram?.usada_gb, { WorkerFormat.gigabytes($0) }), total = present(r.ram?.displayTotal, { WorkerFormat.gigabytes($0) })
        let memory: String? = switch (used, total) {
        case let (u?, t?): "\(u)/\(t) GB"
        case let (u?, nil): "\(u) GB"
        default: nil
        }
        return orMissing([memory, withSwap ? present(r.ram?.swap_gb, { "swap \(WorkerFormat.gigabytes($0)) GB" }) : nil].compactMap { $0 })
    }

    /// "1200 rpm"; nil (sem linha) com a lista ausente, vazia ou sem leitura válida.
    public static func fans(_ r: WorkerReading) -> String? {
        (r.ventoinhas_rpm ?? []).contains { WorkerFormat.valid($0) != nil } ? WorkerFormat.fans(r.ventoinhas_rpm) : nil
    }

    /// Tudo que as linhas mostram, nas duas larguras do compacto, para a assinatura de recarga.
    public static func signature(_ r: WorkerReading) -> String {
        func join(_ v: [String]?) -> String { v.map { $0.joined(separator: ",") } ?? "-" }
        var parts = [join(cpu(r, withLoad: true)), join(cpu(r, withLoad: false)), join(gpu(r)), vram(r) ?? "-",
                     join(ram(r, withSwap: true)), join(ram(r, withSwap: false)), fans(r) ?? "-"]
        for line in [ssd(r), io(r)] { parts.append(line.map { "\(join($0.values))/\(join($0.fallback))" } ?? "-") }
        parts.append(r.isFileServer ? "fs" : "pc")
        return parts.joined(separator: "|")
    }
}

/// Contêineres no rodapé do cartão do servidor de arquivos, no lugar dos processos.
public enum ContainerLines {
    /// Só o servidor de arquivos mostra os contêineres; outra máquina que publique o campo continua com os processos dela.
    public static func containers(_ r: WorkerReading) -> [WorkerReading.Container] { r.isFileServer ? (r.conteineres ?? []) : [] }

    /// "3%", "<1%" (acima de 0 e abaixo de 1) ou "0%"; nil sem o valor.
    public static func cpuText(_ c: WorkerReading.Container) -> String? {
        guard let cpu = WorkerFormat.valid(c.cpu) else { return nil }
        return cpu > 0 && cpu < 1 ? "<1%" : WorkerFormat.percent(cpu)
    }
    /// "49 MB" ou "1,2 GB"; nil sem o valor.
    public static func memoryText(_ c: WorkerReading.Container) -> String? {
        WorkerFormat.valid(c.ram_mb).map { WorkerFormat.megabytesAsGB($0) }
    }
    public static func accessibilityLabel(_ c: WorkerReading.Container) -> String {
        "Contêiner \(c.nome)" + (cpuText(c).map { ", CPU \($0)" } ?? "") + (memoryText(c).map { ", memória \($0)" } ?? "")
    }

    /// Quantos contêineres mostrar, do maior para o menor: todos e, sem altura, os primeiros com "mais N" (nunca "mais 1": a linha
    /// ocupa o lugar do contêiner), até um. Zero é "nenhum", a última alternativa.
    public static func shownCounts(_ n: Int) -> [Int] {
        let n = max(0, n)
        guard n >= 2 else { return n == 1 ? [1, 0] : [0] }
        return [n] + Array(stride(from: n - 2, through: 1, by: -1)) + [0]
    }

    public static func signature(_ r: WorkerReading) -> String {
        containers(r).map { "\($0.nome)=\(cpuText($0) ?? "-")|\(memoryText($0) ?? "-")" }.joined(separator: ",")
    }
}
