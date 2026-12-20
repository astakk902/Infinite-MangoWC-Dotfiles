// Dock de aplicativos - Quickshell
// Aparece ao passar o mouse na borda inferior da tela.
// Clique direito num app: fixar/desafixar da dock, fechar, abrir.
// Recarregar cores: qs -c dock ipc call dock reload
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Widgets
import QtQuick
import "Colors.js" as C

PanelWindow {
    id: root

    // ---------- configuração ----------
    readonly property string pinnedFile: "/home/qprisma/.config/quickshell/dock/pinned.json"
    readonly property string fontName: "JetBrainsMono Nerd Font"
    readonly property int barHeight: 54
    readonly property int itemSize: 42
    readonly property int edgeMargin: 8
    readonly property int stripHeight: 6
    readonly property int menuGap: 6

    // mesma transparência da waybar: alpha(@background, 0.45)
    readonly property color cBg: root.withAlpha(C.bgAlpha, 0.45)
    readonly property color cFg: C.onSurface
    readonly property color cDim: C.outline
    readonly property color cAccent: C.primary
    readonly property color cHover: C.hoverFg
    readonly property color cMenuBg: root.withAlpha(C.bgStrong, 0.92)

    // matugen escreve "#AARRGGBB" (alpha primeiro)
    function withAlpha(hex, a) {
        var h = String(hex).replace("#", "")
        if (h.length === 8)
            h = h.substring(2)
        var r = parseInt(h.substring(0, 2), 16) / 255
        var g = parseInt(h.substring(2, 4), 16) / 255
        var b = parseInt(h.substring(4, 6), 16) / 255
        return Qt.rgba(r, g, b, a)
    }

    // ---------- estado ----------
    property bool revealed: false
    property bool menuOpen: false
    property var menuEntries: []
    property real menuAnchorX: 0
    property var pinnedIds: []

    visible: true
    color: "transparent"

    anchors {
        bottom: true
        left: true
        right: true
    }

    implicitHeight: root.barHeight + root.edgeMargin * 2 + 170
    exclusiveZone: 0
    focusable: false

    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
    WlrLayershell.namespace: "dock"

    // O popup "Config reloaded" só pode ser inibido de dentro do handler.
    Connections {
        target: Quickshell
        function onReloadCompleted() { Quickshell.inhibitReloadPopup() }
    }

    // ---------- região de input ----------
    // Escondida: só um fio na borda inferior captura o mouse.
    // Visível: a área da dock (e do menu) inteira.
    readonly property int dockTop: root.height - root.edgeMargin - root.barHeight
    readonly property int maskTop: !root.revealed
        ? root.height - root.stripHeight
        : root.menuOpen ? Math.min(menu.y, root.dockTop) : root.dockTop

    mask: Region {
        x: 0
        y: root.maskTop
        width: root.width
        height: Math.max(0, root.height - root.maskTop)
    }

    // ---------- auto-mostrar/esconder ----------
    function show() {
        root.revealed = true
        hideTimer.stop()
    }
    function hide() {
        root.menuOpen = false
        root.revealed = false
    }
    // perdeu o hover em algum elemento: agenda o sumiço se nada re-capturar
    function linger() {
        hideTimer.restart()
    }

    Timer {
        id: hideTimer
        interval: 400
        onTriggered: root.hide()
    }

    Item {
        id: hoverZone
        anchors {
            left: parent.left
            right: parent.right
            bottom: parent.bottom
        }
        height: root.revealed ? parent.height : root.stripHeight

        HoverHandler {
            onHoveredChanged: {
                if (hovered)
                    root.show()
                else
                    root.linger()
            }
        }
    }

    // ---------- lista de apps ----------
    // fixados primeiro (na ordem salva), depois as janelas abertas
    property var items: {
        var map = ({})
        var order = []
        function add(key, entry, top) {
            if (!map[key]) {
                map[key] = {
                    key: key,
                    name: entry ? entry.name : (top ? top.appId : key),
                    entry: entry,
                    tops: [],
                    pinned: root.pinnedIds.indexOf(key) >= 0
                }
                order.push(key)
            }
            if (top)
                map[key].tops.push(top)
        }
        for (var i = 0; i < root.pinnedIds.length; i++) {
            var id = root.pinnedIds[i]
            add(id, id.indexOf("app:") === 0 ? null : DesktopEntries.byId(id), null)
        }
        var tops = ToplevelManager.toplevels.values
        for (var j = 0; j < tops.length; j++) {
            var t = tops[j]
            var e = root.entryForAppId(t.appId)
            add(e ? e.id : ("app:" + t.appId), e, t)
        }
        return order.map(function (k) { return map[k] })
    }

    function entryForAppId(appId) {
        if (!appId)
            return null
        var lower = appId.toLowerCase()
        var apps = DesktopEntries.applications.values
        for (var i = 0; i < apps.length; i++)
            if (apps[i].id.toLowerCase() === lower + ".desktop")
                return apps[i]
        for (var j = 0; j < apps.length; j++)
            if (apps[j].id.toLowerCase().startsWith(lower))
                return apps[j]
        for (var k = 0; k < apps.length; k++)
            if ((apps[k].startupClass || "").toLowerCase() === lower)
                return apps[k]
        return null
    }

    function iconSource(item) {
        var name = item.entry ? item.entry.icon : ""
        if (!name && item.tops.length > 0)
            name = item.tops[0].appId || ""
        var path = name ? Quickshell.iconPath(name, true) : ""
        var fallbacks = ["application-x-executable", "application-default-icon", "xorg"]
        for (var i = 0; !path && i < fallbacks.length; i++)
            path = Quickshell.iconPath(fallbacks[i], true)
        return path
    }

    function activate(item) {
        if (item.tops.length > 0) {
            var t = item.tops.find(function (x) { return x.activated }) || item.tops[0]
            t.activate()
        } else if (item.entry) {
            item.entry.execute()
        }
    }

    // ---------- fixar / desafixar ----------
    function pin(key) {
        if (root.pinnedIds.indexOf(key) >= 0)
            return
        root.pinnedIds = root.pinnedIds.concat([key])
        root.savePinned()
    }
    function unpin(key) {
        root.pinnedIds = root.pinnedIds.filter(function (k) { return k !== key })
        root.savePinned()
    }
    function savePinned() {
        pinnedView.setText(JSON.stringify(root.pinnedIds))
    }

    FileView {
        id: pinnedView
        path: root.pinnedFile
        blockLoading: true
        watchChanges: true
        onTextChanged: root.loadPinned()
        Component.onCompleted: root.loadPinned()
    }

    function loadPinned() {
        var t = pinnedView.text
        if (typeof t === "function")
            t = t()
        try {
            var list = JSON.parse(String(t || "[]"))
            if (Array.isArray(list))
                root.pinnedIds = list
        } catch (e) {
            root.pinnedIds = []
        }
    }

    // ---------- menu de contexto ----------
    function openMenu(item, anchorItem) {
        var actions = []
        if (item.pinned)
            actions.push({ label: "Desafixar da dock", act: function () { root.unpin(item.key) } })
        else
            actions.push({ label: "Fixar na dock", act: function () { root.pin(item.key) } })
        if (item.tops.length > 0)
            actions.push({ label: "Fechar janela", act: function () {
                item.tops.slice().forEach(function (t) { t.close() })
            } })
        if (item.entry)
            actions.push({ label: "Abrir app", act: function () { item.entry.execute() } })
        root.menuEntries = actions
        root.menuAnchorX = anchorItem.mapToItem(menu.parent, anchorItem.width / 2, 0).x
        root.menuOpen = true
        hideTimer.stop()
    }

    // ---------- barra ----------
    Item {
        id: dockArea
        anchors.bottom: parent.bottom
        anchors.bottomMargin: root.edgeMargin
        anchors.horizontalCenter: parent.horizontalCenter
        width: bar.width
        height: bar.height

        Rectangle {
            id: bar
            width: Math.max(row.implicitWidth + 20, 64)
            height: root.barHeight
            radius: 16
            color: root.cBg
            border.width: 1
            border.color: C.borderFg
            visible: root.items.length > 0

            y: root.revealed ? 0 : root.barHeight + root.edgeMargin
            opacity: root.revealed ? 1 : 0

            Behavior on y {
                NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
            }
            Behavior on opacity {
                NumberAnimation { duration: 140 }
            }

            HoverHandler {
                onHoveredChanged: {
                    if (hovered)
                        root.show()
                    else
                        root.linger()
                }
            }

            Row {
                id: row
                anchors.centerIn: parent
                spacing: 6

                Repeater {
                    model: root.items

                    delegate: Item {
                        id: cell
                        required property var modelData
                        required property int index

                        width: root.itemSize
                        height: root.itemSize

                        Rectangle {
                            anchors.fill: parent
                            radius: 10
                            color: cellMouse.containsMouse ? root.cHover : "transparent"
                        }

                        IconImage {
                            anchors.centerIn: parent
                            implicitSize: 26
                            source: root.iconSource(cell.modelData)
                        }

                        // sem ícone no tema: mostra a inicial do app
                        Text {
                            anchors.centerIn: parent
                            visible: root.iconSource(cell.modelData) === ""
                            text: (cell.modelData.name || "?").charAt(0).toUpperCase()
                            color: root.cFg
                            font.family: root.fontName
                            font.pixelSize: 18
                        }

                        // indicador de app aberto
                        Rectangle {
                            visible: cell.modelData.tops.length > 0
                            width: 4
                            height: 4
                            radius: 2
                            color: root.cAccent
                            anchors {
                                horizontalCenter: parent.horizontalCenter
                                bottom: parent.bottom
                                bottomMargin: 3
                            }
                        }

                        MouseArea {
                            id: cellMouse
                            anchors.fill: parent
                            hoverEnabled: true
                            acceptedButtons: Qt.LeftButton | Qt.RightButton
                            onClicked: (mouse) => {
                                if (mouse.button === Qt.RightButton)
                                    root.openMenu(cell.modelData, cell)
                                else
                                    root.activate(cell.modelData)
                            }
                        }
                    }
                }
            }
        }
    }

    // ---------- menu ----------
    Rectangle {
        id: menu
        visible: root.menuOpen && root.menuEntries.length > 0
        anchors.bottom: dockArea.top
        anchors.bottomMargin: root.menuGap
        x: Math.max(4, Math.min(root.menuAnchorX - width / 2, root.width - width - 4))
        width: 200
        height: menuColumn.implicitHeight + 12
        radius: 12
        color: root.cMenuBg
        border.width: 1
        border.color: C.borderFg

        HoverHandler {
            onHoveredChanged: {
                if (hovered)
                    root.show()
                else
                    root.linger()
            }
        }

        Column {
            id: menuColumn
            anchors.fill: parent
            anchors.margins: 6
            spacing: 0

            Repeater {
                model: root.menuEntries

                delegate: Rectangle {
                    required property var modelData
                    width: menuColumn.width
                    height: 30
                    radius: 7
                    color: menuMouse.containsMouse ? root.cHover : "transparent"

                    Text {
                        anchors.left: parent.left
                        anchors.leftMargin: 10
                        anchors.verticalCenter: parent.verticalCenter
                        text: parent.modelData.label
                        color: root.cFg
                        font.family: root.fontName
                        font.pixelSize: 12
                    }

                    MouseArea {
                        id: menuMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        onClicked: {
                            parent.modelData.act()
                            root.menuOpen = false
                        }
                    }
                }
            }
        }
    }

    // ---------- ipc ----------
    IpcHandler {
        target: "dock"
        function reload(): void { Quickshell.reload(true) }
        function show(): void { root.show() }
        function hide(): void { root.hide() }
        function toggle(): void { root.revealed ? root.hide() : root.show() }
    }
}
