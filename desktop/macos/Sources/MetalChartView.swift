import AppKit
import GDDesktopFFI
import Metal
import MetalKit
import SwiftUI

private struct ViewportUniforms {
    var viewport: SIMD2<Float>
    var pad: SIMD2<Float> = .zero
}

/// True Direct Metal 120Hz/240Hz ProMotion chart view (`MTKView` + `ChartShader.metal`).
/// Uploads Rust's 32-byte `GdGpuQuad` instance array straight into a persistent shared `MTLBuffer`
/// and draws the entire frame in ONE `drawPrimitives(.triangle, vertexCount: 6, instanceCount: N)` call!
/// Zero `wgpu`, zero `CGImage`, zero GPU->CPU readback!
final class MetalChartMTKView: MTKView, MTKViewDelegate {
    private var commandQueue: MTLCommandQueue?
    private var pipelineState: MTLRenderPipelineState?
    private var quadBuffer: MTLBuffer?
    private let maxQuads = 32_768
    private var chartId: Int64 = 0
    private var dragging = false
    private var lastPoint = NSPoint.zero

    var symbol: String = "XAUUSD"
    var timeframe: String = "M15"
    var onTradeLineCommit: ((Int64, String, Double) -> Void)?

    override init(frame frameRect: CGRect, device: MTLDevice?) {
        let dev = device ?? MTLCreateSystemDefaultDevice()
        super.init(frame: frameRect, device: dev)
        colorPixelFormat = .bgra8Unorm
        clearColor = MTLClearColor(red: 0.067, green: 0.082, blue: 0.106, alpha: 1.0)
        preferredFramesPerSecond = 120
        isPaused = false
        enableSetNeedsDisplay = true
        delegate = self
        setupMetal(device: dev)
    }

    @available(*, unavailable)
    required init(coder: NSCoder) { fatalError("init(coder:) not used") }

    private func setupMetal(device: MTLDevice?) {
        guard let device else { return }
        commandQueue = device.makeCommandQueue()
        quadBuffer = device.makeBuffer(length: maxQuads * MemoryLayout<GdGpuQuad>.stride, options: .storageModeShared)
        guard let lib = device.makeDefaultLibrary(),
              let vs = lib.makeFunction(name: "chart_vs"),
              let fs = lib.makeFunction(name: "chart_fs")
        else { return }
        let desc = MTLRenderPipelineDescriptor()
        desc.vertexFunction = vs
        desc.fragmentFunction = fs
        desc.colorAttachments[0].pixelFormat = colorPixelFormat
        desc.colorAttachments[0].isBlendingEnabled = true
        desc.colorAttachments[0].sourceRGBBlendFactor = .sourceAlpha
        desc.colorAttachments[0].destinationRGBBlendFactor = .oneMinusSourceAlpha
        desc.colorAttachments[0].sourceAlphaBlendFactor = .one
        desc.colorAttachments[0].destinationAlphaBlendFactor = .oneMinusSourceAlpha
        pipelineState = try? device.makeRenderPipelineState(descriptor: desc)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil && chartId == 0 {
            let scale = Float(window?.backingScaleFactor ?? 2.0)
            chartId = symbol.withCString { sym in
                timeframe.withCString { tf in
                    gd_chart_create(sym, tf, Float(max(bounds.width, 320)), Float(max(bounds.height, 200)), scale)
                }
            }
            // What arrived before there was a chart to draw it on.
            if !bars.isEmpty { loadBars(json: bars) }
            if !studies.isEmpty { applyStudies(specsJSON: studies) }
            setNeedsDisplay(bounds)
        }
    }

    deinit {
        if chartId > 0 { gd_chart_destroy(chartId) }
    }

    private var bars = ""
    private var studies = ""

    /// Called on every screen update: only something new is loaded. Studies are
    /// drawn from the candles, so new candles need them again.
    func load(bars newBars: String, studies newStudies: String) {
        let fresh = newBars != bars
        let changed = newStudies != studies
        bars = newBars
        studies = newStudies
        if fresh && !bars.isEmpty { loadBars(json: bars) }
        if (fresh || changed) && !studies.isEmpty { applyStudies(specsJSON: studies) }
    }

    private func loadBars(json: String) {
        guard chartId > 0 else { return }
        json.withCString { _ = gd_chart_set_bars_json(chartId, $0) }
        setNeedsDisplay(bounds)
    }

    private func applyStudies(specsJSON: String) {
        guard chartId > 0 else { return }
        specsJSON.withCString { _ = gd_chart_set_studies_json(chartId, $0) }
        setNeedsDisplay(bounds)
    }

    func setDom(rowsJSON: String, visible: Bool) {
        guard chartId > 0 else { return }
        rowsJSON.withCString { _ = gd_chart_set_dom_json(chartId, $0, visible ? 1 : 0) }
        setNeedsDisplay(bounds)
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
        guard chartId > 0 else { return }
        let scale = Float(window?.backingScaleFactor ?? 2.0)
        gd_chart_resize(chartId, Float(max(bounds.width, 64)), Float(max(bounds.height, 64)), scale)
    }

    func draw(in view: MTKView) {
        guard chartId > 0,
              let queue = commandQueue,
              let pso = pipelineState,
              let qbuf = quadBuffer,
              let rpd = view.currentRenderPassDescriptor,
              let drawable = view.currentDrawable
        else { return }

        // Zero-readback direct copy into unified Apple Silicon / Metal shared GPU buffer
        let dst = qbuf.contents().bindMemory(to: GdGpuQuad.self, capacity: maxQuads)
        let count = Int(gd_chart_copy_quads(chartId, dst, maxQuads))
        guard count > 0, let cmd = queue.makeCommandBuffer(), let enc = cmd.makeRenderCommandEncoder(descriptor: rpd) else { return }

        var uniforms = ViewportUniforms(viewport: SIMD2<Float>(Float(max(bounds.width, 1)), Float(max(bounds.height, 1))))
        enc.setRenderPipelineState(pso)
        enc.setVertexBytes(&uniforms, length: MemoryLayout<ViewportUniforms>.stride, index: 0)
        enc.setVertexBuffer(qbuf, offset: 0, index: 1)
        enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: count)
        enc.endEncoding()
        cmd.present(drawable)
        cmd.commit()
    }

    override func mouseDown(with event: NSEvent) {
        dragging = true
        lastPoint = convert(event.locationInWindow, from: nil)
        let yFlip = Float(bounds.height - lastPoint.y)
        let json = "{\"kind\":\"down\",\"x\":\(Float(lastPoint.x)),\"y\":\(yFlip)}"
        json.withCString { if let out = gd_chart_pointer_event(chartId, $0) { gd_desktop_string_free(out) } }
        setNeedsDisplay(bounds)
    }

    override func mouseDragged(with event: NSEvent) {
        guard dragging, chartId > 0 else { return }
        let pt = convert(event.locationInWindow, from: nil)
        let dx = Float(pt.x - lastPoint.x)
        let dy = Float(lastPoint.y - pt.y)
        lastPoint = pt
        let json = "{\"kind\":\"pan\",\"dx\":\(dx),\"dy\":\(dy)}"
        json.withCString { if let out = gd_chart_pointer_event(chartId, $0) { gd_desktop_string_free(out) } }
        setNeedsDisplay(bounds)
    }

    override func mouseUp(with event: NSEvent) {
        dragging = false
        let pt = convert(event.locationInWindow, from: nil)
        let yFlip = Float(bounds.height - pt.y)
        let json = "{\"kind\":\"up\",\"x\":\(Float(pt.x)),\"y\":\(yFlip)}"
        json.withCString { ptr in
            if let out = gd_chart_pointer_event(chartId, ptr) {
                let s = String(cString: out)
                gd_desktop_string_free(out)
                if s.contains("trade_line_drag_commit"),
                   let data = s.data(using: .utf8),
                   let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                   let ticket = obj["ticket"] as? Int64,
                   let role = obj["role"] as? String,
                   let px = obj["new_price"] as? Double
                {
                    onTradeLineCommit?(ticket, role, px)
                }
            }
        }
        setNeedsDisplay(bounds)
    }

    override func scrollWheel(with event: NSEvent) {
        guard chartId > 0 else { return }
        let pt = convert(event.locationInWindow, from: nil)
        let factor = event.scrollingDeltaY > 0 ? 0.90 : 1.12
        let json = "{\"kind\":\"zoom\",\"factor\":\(factor),\"anchor_x\":\(Float(pt.x))}"
        json.withCString { if let out = gd_chart_pointer_event(chartId, $0) { gd_desktop_string_free(out) } }
        setNeedsDisplay(bounds)
    }
}

struct MetalChartView: NSViewRepresentable {
    let symbol: String
    let timeframe: String
    let barsJSON: String
    let studiesJSON: String
    let domVisible: Bool

    func makeNSView(context: Context) -> MetalChartMTKView {
        let view = MetalChartMTKView(frame: .zero, device: MTLCreateSystemDefaultDevice())
        view.symbol = symbol
        view.timeframe = timeframe
        return view
    }

    func updateNSView(_ nsView: MetalChartMTKView, context: Context) {
        nsView.symbol = symbol
        nsView.timeframe = timeframe
        nsView.load(bars: barsJSON, studies: studiesJSON)
        nsView.setDom(rowsJSON: "[]", visible: domVisible)
    }
}
