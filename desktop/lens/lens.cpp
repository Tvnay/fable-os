// SPDX-License-Identifier: GPL-2.0-or-later
// Fable Lens: a KWin effect that draws liquid glass behind Fable OS's dock, control centre and KDE app windows.
// The shell tells it where the glass is; everything behind, moving windows included, is refracted.
#include "effect/effect.h"
#include "effect/offscreeneffect.h"
#include "effect/effecthandler.h"
#include "effect/effectwindow.h"
#include "core/rendertarget.h"
#include "core/renderviewport.h"
#include "opengl/glframebuffer.h"
#include "opengl/glshader.h"
#include "opengl/glshadermanager.h"
#include "opengl/gltexture.h"
#include "opengl/glvertexbuffer.h"
#include "scene/backgroundeffectitem.h"
#include "scene/windowitem.h"
#include <QDBusConnection>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QStandardPaths>
#include <QGuiApplication>
#include <QPalette>
#include <QTimer>
#include <epoxy/gl.h>
#include <map>
#include <unordered_map>

namespace KWin
{
static const int PAD = 48;   // how far outside the glass the optics may look, logical px

static const char *HEAD = R"(
uniform sampler2D sampler;
uniform vec2 size;
uniform float radius;
uniform float rim;
uniform float pad;
uniform float fade;
uniform float frost;    // blur level in the middle, 0 for clear glass
uniform float shade;
float lod = 0.0;
in vec2 texcoord0;
out vec4 fragColor;
vec3 backdrop(vec2 p) { vec2 t = (p + size * 0.5 + pad) / (size + 2.0 * pad); t.y = 1.0 - t.y;
    if (lod < 0.05) return textureLod(sampler, t, 0.0).rgb;
    vec2 o = exp2(lod) * 0.75 / (size + 2.0 * pad);     // four taps hide the mip level's blocks
    return 0.25 * (textureLod(sampler, t + o, lod) + textureLod(sampler, t - o, lod) + textureLod(sampler, t + vec2(o.x, -o.y), lod) + textureLod(sampler, t + vec2(-o.x, o.y), lod)).rgb;
}
)";
static const char *OPTICS =
#include "optics.inc"
    ;
static const char *TAIL = "void main() {\n    vec2 p = (texcoord0 - 0.5) * size;\n    lod = frost * smoothstep(0.0, rim, -box(p, size * 0.5, min(radius, min(size.x, size.y) * 0.5)));\n    fragColor = glass(p, size * 0.5, radius, rim, shade) * fade;\n}\n";

// Exists while the lens is on trial. If KWin dies in that time the file stays, and the restarted KWin leaves the lens off.
static QString trialFile() { return QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + QStringLiteral("/fable-os/lens-trial"); }

// The bar: the open app's top edge stretched upwards, dimmed until white text is readable on it.
static const char *BAR = R"(
uniform sampler2D sampler;
in vec2 texcoord0;
out vec4 fragColor;
void main() {
    vec3 c = texture(sampler, vec2(texcoord0.x, 0.5)).rgb;
    c *= min(1.0, 0.26 / max(dot(c, vec3(0.2126, 0.7152, 0.0722)), 1e-3));
    vec3 tint = vec3(0.114, 0.118, 0.137);      // the menu widget lays this over the bar at 34%, so allow for it
    fragColor = vec4(clamp((c - 0.34 * tint) / 0.66, 0.0, 1.0), 1.0);
}
)";

// An app window: its dark background colours become see-through, text and icons stay solid, corners are rounded.
static const char *APP = R"(
uniform sampler2D sampler;
uniform vec4 modulation;
uniform vec4 frame;     // window frame inside the texture: x, y, width, height
uniform vec2 full;      // texture size
uniform float radius;
uniform float glassy;
in vec2 texcoord0;
out vec4 fragColor;
void main() {
    vec4 c = texture(sampler, texcoord0);
    vec2 t = vec2(texcoord0.x, 1.0 - texcoord0.y) * full - frame.xy;
    vec2 q = abs(t - frame.zw * 0.5) - frame.zw * 0.5;
    if (glassy > 0.5 && max(q.x, q.y) < 2.0) {      // 2: also covers the decoration's own outline
        float light = max(c.r, max(c.g, c.b));
        c *= mix(0.30, 1.0, smoothstep(0.18, 0.40, light));
        float edge = min(max(q.x, q.y) + radius, 0.0) + length(max(q + radius, 0.0)) - radius;
        c = mix(vec4(0.0, 0.0, 0.0, 0.28), c, clamp(0.5 - edge, 0.0, 1.0));     // shadow outside the curve
    }
    fragColor = c * modulation;
}
)";
// Apps drawn in the colour scheme. Browsers, video and image viewers stay solid: dark pixels there are content.
static const char *APPS[] = {"org.kde.dolphin", "systemsettings", "org.kde.konsole", "org.kde.kate", "org.kde.kwrite", "org.kde.ark", "org.kde.plasma-systemmonitor", "org.kde.kcalc",
                             "org.kde.kinfocenter", "org.kde.discover", "org.kde.kwalletmanager", "org.kde.partitionmanager", "org.kde.filelight", "org.kde.kdeconnect", "fable-store"};

struct Pane { RectF rect; float radius; float rim; float frost = 0; float shade = 0; };

class FableLens : public OffscreenEffect
{
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.fableos.Lens")
public:
    FableLens()
    {
        QDir().mkpath(QFileInfo(trialFile()).path());
        QFile trial(trialFile());
        if (!trial.open(QIODevice::WriteOnly)) return;
        trial.close();
        QTimer::singleShot(30000, this, [] { QFile::remove(trialFile()); });
        const bool es = !epoxy_is_desktop_gl();
        const QByteArray source = QByteArray(es ? "#version 300 es\nprecision highp float;\n" : "#version 140\n") + HEAD + OPTICS + TAIL;
        m_shader = ShaderManager::instance()->generateCustomShader(ShaderTrait::MapTexture, QByteArray(), source);
        m_barShader = ShaderManager::instance()->generateCustomShader(ShaderTrait::MapTexture, QByteArray(), QByteArray(es ? "#version 300 es\nprecision highp float;\n" : "#version 140\n") + BAR);
        m_appShader = ShaderManager::instance()->generateCustomShader(ShaderTrait::MapTexture, QByteArray(), QByteArray(es ? "#version 300 es\nprecision highp float;\n" : "#version 140\n") + APP);
        if (!m_shader || !m_barShader || !m_appShader) return;   // stay inert; the shell keeps its own glass
        connect(effects, &EffectsHandler::windowAdded, this, &FableLens::attach);
        connect(effects, &EffectsHandler::windowDeleted, this, [this](EffectWindow *w) { m_items.erase(w); });
        for (EffectWindow *w : effects->stackingOrder()) attach(w);
        QDBusConnection::sessionBus().registerObject(QStringLiteral("/FableLens"), this, QDBusConnection::ExportScriptableSlots);
    }
    ~FableLens() override
    {
        QFile::remove(trialFile());
        QDBusConnection::sessionBus().unregisterObject(QStringLiteral("/FableLens"));
    }

    static bool supported() { return OffscreenEffect::supported() && !QFile::exists(trialFile()); }
    bool isActive() const override { return m_shader && !m_items.empty() && !effects->isScreenLocked(); }
    int requestedEffectChainPosition() const override { return 21; }   // beside blur

    bool drawWindow(const RenderTarget &target, const RenderViewport &viewport, EffectWindow *w, int mask, const Region &region, WindowPaintData &data) override
    {
        if (m_items.contains(w)) {
            for (const Pane &pane : panes(w)) paint(target, viewport, w, region, data, pane);
            if (isBar(w) && appUnder(w)) paintBar(target, viewport, w, region, data);
        }
        if (!isApp(w)) return effects->drawWindow(target, viewport, w, mask, region, data);
        const RectF outer = w->expandedGeometry(), f = w->frameGeometry();
        {
            ShaderBinder binder(m_appShader.get());
            m_appShader->setUniform("frame", QVector4D(f.x() - outer.x(), f.y() - outer.y(), f.width(), f.height()));
            m_appShader->setUniform("full", QVector2D(outer.width(), outer.height()));
            m_appShader->setUniform("radius", radiusOf(w));
            m_appShader->setUniform("glassy", glassy(w) ? 1.0f : 0.0f);
        }
        return OffscreenEffect::drawWindow(target, viewport, w, mask, region, data);
    }
    void prePaintWindow(RenderView *view, EffectWindow *w, WindowPrePaintData &data) override
    {
        if (isApp(w) && glassy(w)) data.setTranslucent();
        effects->prePaintWindow(view, w, data);
    }

public Q_SLOTS:
    // Glass inside shell windows of this size: "x,y,width,height,radius,rim[,frost];..." in window coordinates.
    Q_SCRIPTABLE bool setGlass(int width, int height, const QString &spec)
    {
        QList<Pane> list;
        for (const QString &part : spec.split(u';', Qt::SkipEmptyParts)) {
            const QStringList f = part.split(u',');
            if ((f.size() != 6 && f.size() != 7) || list.size() == 32) return false;
            double v[7] = {};
            for (int i = 0; i < f.size(); ++i) {
                bool ok;
                v[i] = f[i].toDouble(&ok);
                if (!ok || !(v[i] >= 0 && v[i] <= 16384)) return false;
            }
            if (v[2] < 1 || v[3] < 1 || v[5] < 1) return false;
            list.append({RectF(v[0], v[1], v[2], v[3]), float(v[4]), float(v[5]), std::min(float(v[6]), 5.0f), v[6] > 0 ? 0.8f : 0.0f});
        }
        if (m_specs.size() > 64) m_specs.clear();
        m_specs.insert({width, height}, list);
        for (EffectWindow *w : effects->stackingOrder()) update(w);
        effects->addRepaintFull();
        return true;
    }

private:
    static bool isShell(EffectWindow *w) { return w->windowClass().contains(QLatin1String("plasmashell")) && !w->isDesktop(); }
    static bool isApp(EffectWindow *w)
    {
        if (!w->isNormalWindow() && !w->isDialog()) return false;
        const QStringList names = w->windowClass().split(u' ');
        return std::any_of(std::begin(APPS), std::end(APPS), [&](const char *app) { return names.contains(QLatin1String(app)); });
    }
    // Light colour schemes and full screen keep solid windows.
    static bool glassy(EffectWindow *w) { return !w->isFullScreen() && qGuiApp->palette().color(QPalette::Window).lightness() < 128; }
    static bool maximised(EffectWindow *w) { return w->frameGeometry().width() >= effects->clientArea(MaximizeArea, w).width(); }
    static float radiusOf(EffectWindow *w) { return maximised(w) ? 0 : 16; }
    QList<Pane> panes(EffectWindow *w) const
    {
        if (isApp(w)) {
            if (!glassy(w)) return {};
            const RectF all(QPointF(0, 0), w->frameGeometry().size());
            // A maximised window has no visible edge, so its rim lies outside the frame and is cut off.
            return {{maximised(w) ? all.adjusted(-30, -30, 30, 30) : all, radiusOf(w), 20, 3.6f, 1.0f}};
        }
        const QSize s = w->frameGeometry().size().toSize();
        return m_specs.value({s.width(), s.height()});
    }
    static bool isBar(EffectWindow *w)
    {
        const RectF screen = effects->clientArea(ScreenArea, w), f = w->frameGeometry();
        return w->isDock() && f.topLeft() == screen.topLeft() && f.width() == screen.width();
    }
    // Is a maximised window touching the bar, with nothing but the shell above it?
    static bool appUnder(EffectWindow *bar)
    {
        const RectF f = bar->frameGeometry();
        for (EffectWindow *w : effects->stackingOrder()) {
            const RectF g = w->frameGeometry();
            if (w->isNormalWindow() && !w->isMinimized() && !w->isDeleted() && w->isVisible() && w->isOnCurrentDesktop()
                && std::abs(g.top() - f.bottom()) <= 1 && g.left() <= f.left() && g.right() >= f.right()) return true;
        }
        return false;
    }
    void attach(EffectWindow *w)
    {
        if (!isShell(w) && !isApp(w)) return;
        if (isApp(w)) { redirect(w); setShader(w, m_appShader.get()); }
        connect(w, &EffectWindow::windowFrameGeometryChanged, this, [this](EffectWindow *w) { update(w); });
        update(w);
    }
    // The background item makes KWin repaint everything under the glass whenever any of it changes.
    void update(EffectWindow *w)
    {
        if (w->isDeleted() || (!isShell(w) && !isApp(w))) return;
        RectF bounds;
        if (isApp(w)) bounds = RectF(QPointF(0, 0), w->frameGeometry().size());     // even while solid: the scheme may turn dark
        else for (const Pane &p : panes(w)) bounds = bounds.united(p.rect);
        if (isBar(w)) bounds = RectF(0, 0, w->frameGeometry().width(), w->frameGeometry().height() + 4);
        else if (!bounds.isEmpty()) bounds = bounds.adjusted(-PAD, -PAD, PAD, PAD);
        if (bounds.isEmpty()) { m_items.erase(w); return; }
        auto &item = m_items[w];
        if (!item) item = std::make_unique<BackgroundEffectItem>(w->windowItem());
        item->setPixelsToExpandRepaintsBelowOpaqueRegions(PAD);
        item->setEffectBoundingRect(bounds);
    }
    void paint(const RenderTarget &target, const RenderViewport &viewport, EffectWindow *w, const Region &region, const WindowPaintData &data, const Pane &pane)
    {
        const RectF frame = w->frameGeometry();
        const RectF at(frame.x() + pane.rect.x() * data.xScale() + data.xTranslation(), frame.y() + pane.rect.y() * data.yScale() + data.yTranslation(),
                       pane.rect.width() * data.xScale(), pane.rect.height() * data.yScale());
        const Rect device = viewport.mapToDeviceCoordinatesAligned(at);
        Region dirty = region.intersected(device);
        if (isApp(w)) dirty = dirty.intersected(viewport.mapToDeviceCoordinatesAligned(RectF(at.x() - std::min(0.0, pane.rect.x()) * data.xScale(), at.y() - std::min(0.0, pane.rect.y()) * data.yScale(), frame.width() * data.xScale(), frame.height() * data.yScale())));
        if (device.isEmpty() || dirty.isEmpty()) return;

        GLTexture *behind = capture(target, viewport, at.adjusted(-PAD, -PAD, PAD, PAD).toRect(), pane.frost > 0);
        if (!behind) return;

        ShaderBinder binder(m_shader.get());
        QMatrix4x4 matrix = viewport.projectionMatrix();
        matrix.translate(device.x(), device.y());
        const float s = viewport.scale();
        m_shader->setUniform(GLShader::Mat4Uniform::ModelViewProjectionMatrix, matrix);
        m_shader->setUniform("size", QVector2D(device.width(), device.height()));
        m_shader->setUniform("radius", pane.radius * s);
        m_shader->setUniform("rim", pane.rim * s);
        m_shader->setUniform("pad", PAD * s);
        m_shader->setUniform("frost", pane.frost > 0 ? pane.frost + std::log2(s) : 0.0f);
        m_shader->setUniform("shade", pane.shade);
        m_shader->setUniform("fade", float(w->opacity() * data.opacity()));

        draw(behind, device, dirty);
    }
    void paintBar(const RenderTarget &target, const RenderViewport &viewport, EffectWindow *w, const Region &region, const WindowPaintData &data)
    {
        const RectF f = w->frameGeometry();
        const Rect device = viewport.mapToDeviceCoordinatesAligned(f.translated(data.xTranslation(), data.yTranslation()));
        const Region dirty = region.intersected(device);
        if (dirty.isEmpty()) return;
        GLTexture *edge = capture(target, viewport, Rect(f.x(), f.bottom() + 2, f.width(), 1));
        if (!edge) return;
        ShaderBinder binder(m_barShader.get());
        QMatrix4x4 matrix = viewport.projectionMatrix();
        matrix.translate(device.x(), device.y());
        m_barShader->setUniform(GLShader::Mat4Uniform::ModelViewProjectionMatrix, matrix);
        draw(edge, device, dirty);
    }
    // Copies what is already on screen in this logical rectangle.
    GLTexture *capture(const RenderTarget &target, const RenderViewport &viewport, const Rect &wide, bool mips = false)
    {
        const QSize pixels(std::ceil(wide.width() * viewport.scale()), std::ceil(wide.height() * viewport.scale()));
        if (m_copies.size() > 16) m_copies.clear();     // resizing a window leaves old sizes behind
        auto &copy = m_copies[{pixels.width(), pixels.height()}];
        if (!copy.texture) {
            copy.texture = GLTexture::allocate(GL_RGBA8, pixels, std::max(1, std::min(6, int(std::log2(std::max(1, std::min(pixels.width(), pixels.height())))) + 1)));
            if (!copy.texture) return nullptr;
            copy.texture->setFilter(GL_LINEAR);
            copy.texture->setWrapMode(GL_CLAMP_TO_EDGE);
            copy.buffer = std::make_unique<GLFramebuffer>(copy.texture.get());
        }
        if (!copy.buffer->valid() || !copy.buffer->blitFromRenderTarget(target, viewport, wide, Rect(QPoint(0, 0), pixels))) return nullptr;
        copy.texture->setFilter(mips ? GL_LINEAR_MIPMAP_LINEAR : GL_LINEAR);
        if (mips) { copy.texture->bind(); copy.texture->generateMipmaps(); copy.texture->unbind(); }
        return copy.texture.get();
    }
    static void draw(GLTexture *texture, const Rect &device, const Region &dirty)
    {
        QList<GLVertex2D> quads;
        for (const Rect &r : dirty.rects()) {
            const float x0 = r.x() - device.x(), y0 = r.y() - device.y(), x1 = x0 + r.width(), y1 = y0 + r.height();
            const auto v = [&](float x, float y) { return GLVertex2D{{x, y}, {x / device.width(), y / device.height()}}; };
            quads << v(x0, y0) << v(x1, y0) << v(x1, y1) << v(x1, y1) << v(x0, y1) << v(x0, y0);
        }
        GLVertexBuffer *vbo = GLVertexBuffer::streamingBuffer();
        vbo->reset();
        vbo->setVertices(std::span<const GLVertex2D>(quads.constData(), quads.size()));
        glEnable(GL_BLEND);
        glBlendFunc(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
        texture->bind();
        vbo->render(GL_TRIANGLES);
        texture->unbind();
        glDisable(GL_BLEND);
    }

    struct Copy { std::unique_ptr<GLTexture> texture; std::unique_ptr<GLFramebuffer> buffer; };
    std::unique_ptr<GLShader> m_shader, m_barShader, m_appShader;
    QHash<std::pair<int, int>, QList<Pane>> m_specs;
    std::map<std::pair<int, int>, Copy> m_copies;
    std::unordered_map<EffectWindow *, std::unique_ptr<BackgroundEffectItem>> m_items;
};

KWIN_EFFECT_FACTORY_SUPPORTED(FableLens, "lens.json", return FableLens::supported();)
} // namespace KWin
#include "lens.moc"
