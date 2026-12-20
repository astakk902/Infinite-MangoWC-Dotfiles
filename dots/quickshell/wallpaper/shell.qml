// Seletor de wallpapers - Quickshell + swaybg
// Abre/fecha: qs -c wallpaper ipc call wallpaper toggle
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import "Colors.js" as C

ShellRoot {
    id: root

    // ---------- configuração ----------
    readonly property string wallpaperDir: "/home/qprisma/Imagens/wallpapers"
    readonly property string applyScript: "/home/qprisma/.config/mango/scripts/wallpaper.sh"
    readonly property string stateFile: "/home/qprisma/.config/wallpaper/current"
    // >0 = fade próprio do seletor (awww aplica na hora, o fade por cima é
    // mais leve que a animação do daemon nessa GPU)
    readonly property int fadeDuration: 650

    readonly property color cBg: C.bgAlpha
    readonly property color cFg: C.onSurface
    readonly property color cDim: C.outline
    readonly property color cAccent: C.primary
    readonly property color cRed: C.error
    readonly property string fontName: "JetBrainsMono Nerd Font"

    // ---------- estado ----------
    property bool shown: false
    property var wallpapers: []
    property string currentPath: ""
    property string errorText: ""

    // transição: imagem antiga em fade enquanto o swaybg troca por baixo
    property bool fadeActive: false
    property string pendingPath: ""

    // ---------- processos ----------
    Process {
        id: pList
        command: ["sh", "-c",
            "find \"$1\" -maxdepth 1 -type f \\( -iname '*.png' -o -iname '*.jpg' -o -iname '*.jpeg' \\) -print0 | sort -z",
            "sh", root.wallpaperDir]
        stdout: StdioCollector {
            onStreamFinished: {
                root.wallpapers = text.split("\u0000").filter(p => p !== "")
                root.syncIndex()
            }
        }
    }

    // lê o wallpaper salvo de forma síncrona no startup e observa mudanças
    // (inclusive quando o script é rodado por fora, num terminal)
    FileView {
        id: stateView
        path: root.stateFile
        watchChanges: true
        blockLoading: true
    }

    Process {
        id: pApply
        stderr: StdioCollector {
            onStreamFinished: if (text.trim() !== "") root.errorText = text.trim()
        }
    }

    // ---------- funções ----------
    function open() {
        root.errorText = ""
        root.shown = true
        // re-sincroniza caso o wallpaper tenha sido trocado por fora
        const p = stateView.text().trim()
        if (p !== "" && p !== root.currentPath) {
            root.currentPath = p
            root.syncIndex()
        }
        root.refresh()
        grid.forceActiveFocus()
    }

    function close() {
        root.shown = false
    }

    function refresh() {
        if (!pList.running) pList.running = true
    }

    function runApply(path) {
        pApply.command = [root.applyScript, path]
        pApply.running = true
    }

    function apply(path) {
        if (pApply.running || root.fadeActive) return
        const old = root.currentPath
        root.errorText = ""
        root.currentPath = path

        // primeiro wallpaper da sessão, clique no atual ou transição feita
        // pelo daemon (awww/swww): aplica direto
        if (old === "" || old === path || root.fadeDuration <= 0) {
            root.runApply(path)
            return
        }

        root.pendingPath = path
        fadeImg.opacity = 1
        fadeImg.source = old
        root.fadeActive = true
        if (fadeImg.status === Image.Ready)
            fadeDelay.restart()
    }

    // chamado quando a imagem antiga já pode ser exibida
    function startFade() {
        if (root.pendingPath === "") return
        root.runApply(root.pendingPath)
        root.pendingPath = ""
        fadeAnim.restart()
    }

    function syncIndex() {
        const i = root.wallpapers.indexOf(root.currentPath)
        if (i >= 0) grid.currentIndex = i
    }

    function baseName(p) {
        const parts = p.split("/")
        return parts[parts.length - 1]
    }

    onShownChanged: if (shown) grid.forceActiveFocus()

    // O popup "Config reloaded" só pode ser inibido de dentro do handler de
    // reloadCompleted (o flag é limpo antes da checagem em cada reload).
    Connections {
        target: Quickshell
        function onReloadCompleted() { Quickshell.inhibitReloadPopup() }
    }

    Component.onCompleted: {
        const p = stateView.text().trim()
        if (p !== "") {
            root.currentPath = p
            root.syncIndex()
        }
        root.refresh()
    }

    IpcHandler {
        target: "wallpaper"
        function reload(): void { Quickshell.reload(true) }
        function toggle(): void { root.shown ? root.close() : root.open() }
        function open(): void { root.open() }
        function close(): void { root.close() }
        function refresh(): void { root.refresh() }
        function apply(path: string): void { root.apply(path) }
        function current(): string { return root.currentPath }
        function state(): string {
            return JSON.stringify({ shown: root.shown, w: selector.width, h: selector.height, fading: root.fadeActive, cur: root.currentPath })
        }
    }

    // ---------- janela do seletor ----------
    PanelWindow {
        id: selector

        // A janela fica sempre mapeada: alternar `visible` neste compositor
        // tem atraso de 2-4s. Escondida = 1x1 (não captura cliques).
        // Ancorada só no topo: com altura 0 e 4 bordas ancoradas o compositor
        // estica a janela para a tela inteira, engolindo cliques e arrastos.
        visible: true
        color: "transparent"

        anchors.top: true
        margins.top: 38

        implicitWidth: root.shown ? 900 : 1
        implicitHeight: root.shown ? 580 : 0
        exclusiveZone: 0
        focusable: true

        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: root.shown ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
        WlrLayershell.namespace: "wallpaper"

        Rectangle {
            anchors.fill: parent
            visible: root.shown
            radius: 14
            color: root.cBg
            border.width: 1
            border.color: C.borderFg

            Column {
                id: col
                anchors {
                    fill: parent
                    margins: 16
                }
                spacing: 10

                // cabeçalho
                Item {
                    width: parent.width
                    height: 20

                    Row {
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 8
                        Text {
                            font.family: root.fontName
                            font.pixelSize: 14
                            font.bold: true
                            color: root.cFg
                            text: "󰸉  Wallpapers"
                        }
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            font.family: root.fontName
                            font.pixelSize: 10
                            color: root.cDim
                            text: root.wallpapers.length + " imagens"
                        }
                    }

                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        font.family: root.fontName
                        font.pixelSize: 12
                        color: root.cDim
                        text: "✕"
                        MouseArea {
                            anchors.fill: parent
                            anchors.margins: -6
                            onClicked: root.close()
                        }
                    }
                }

                Rectangle {
                    width: parent.width
                    height: 1
                    color: C.borderFg
                }

                // grade de wallpapers
                GridView {
                    id: grid
                    width: parent.width
                    height: col.height - 20 - 1 - 16 - 30

                    clip: true
                    cellWidth: Math.floor(width / 4)
                    cellHeight: Math.floor(cellWidth * 9 / 16) + 12
                    boundsBehavior: Flickable.StopAtBounds
                    model: root.wallpapers

                    Keys.onPressed: (e) => {
                        if (e.key === Qt.Key_Escape) {
                            root.close()
                            e.accepted = true
                        } else if (e.key === Qt.Key_Return || e.key === Qt.Key_Enter) {
                            const p = root.wallpapers[grid.currentIndex]
                            if (p) root.apply(p)
                            e.accepted = true
                        }
                    }

                    delegate: Item {
                        required property var modelData
                        required property int index

                        width: grid.cellWidth
                        height: grid.cellHeight

                        Rectangle {
                            id: thumb
                            anchors.fill: parent
                            anchors.margins: 5
                            radius: 10
                            clip: true
                            color: C.softFg
                            border.width: (modelData === root.currentPath || GridView.isCurrentItem) ? 2 : 1
                            border.color: modelData === root.currentPath ? root.cAccent
                                : GridView.isCurrentItem ? C.borderStrong : C.hoverFg

                            Image {
                                anchors.fill: parent
                                anchors.margins: thumb.border.width
                                source: modelData
                                asynchronous: true
                                sourceSize.width: 400
                                fillMode: Image.PreserveAspectCrop
                                cache: true
                            }

                            // nome do arquivo ao passar o mouse
                            Rectangle {
                                anchors {
                                    left: parent.left
                                    right: parent.right
                                    bottom: parent.bottom
                                }
                                height: 22
                                visible: hover.containsMouse
                                color: C.bgStrong

                                Text {
                                    anchors {
                                        fill: parent
                                        leftMargin: 8
                                        rightMargin: 8
                                    }
                                    verticalAlignment: Text.AlignVCenter
                                    elide: Text.ElideMiddle
                                    font.family: root.fontName
                                    font.pixelSize: 9
                                    color: root.cFg
                                    text: root.baseName(modelData)
                                }
                            }

                            // marcação do wallpaper atual
                            Rectangle {
                                anchors {
                                    top: parent.top
                                    right: parent.right
                                    margins: 8
                                }
                                width: 18
                                height: 18
                                radius: 9
                                visible: modelData === root.currentPath
                                color: root.cAccent
                                Text {
                                    anchors.centerIn: parent
                                    font.family: root.fontName
                                    font.pixelSize: 10
                                    color: root.cBg
                                    text: "✓"
                                }
                            }
                        }

                        MouseArea {
                            id: hover
                            anchors.fill: parent
                            hoverEnabled: true
                            onClicked: root.apply(modelData)
                        }
                    }
                }

                // rodapé
                Text {
                    width: parent.width
                    font.family: root.fontName
                    font.pixelSize: 10
                    color: root.errorText !== "" ? root.cRed : root.cDim
                    elide: Text.ElideMiddle
                    text: root.errorText !== ""
                        ? root.errorText
                        : (root.currentPath !== ""
                            ? "aplicado: " + root.baseName(root.currentPath) + "  ·  clique para trocar  ·  Esc para fechar"
                            : "clique para aplicar  ·  Esc para fechar")
                }
            }
        }
    }

    // ---------- janela da transição ----------
    // Camada Bottom: acima do swaybg, abaixo das janelas. Mostra o wallpaper
    // antigo em opacidade 1 e faz fade-out enquanto o swaybg já está no novo.
    // Sempre mapeada; 1x1 quando ociosa (não captura cliques).
    PanelWindow {
        id: fadeWin

        visible: true
        color: "transparent"

        anchors {
            top: true
            bottom: true
            left: true
            right: true
        }

        // máscara de input vazia: esta janela é só visual, nunca recebe
        // cliques (mesmo sendo fullscreen o tempo todo)
        mask: Region {}

        implicitWidth: 1
        implicitHeight: 1
        exclusiveZone: -1
        focusable: false

        WlrLayershell.layer: WlrLayer.Bottom
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
        WlrLayershell.namespace: "wallpaper-fade"

        Image {
            id: fadeImg
            anchors.fill: parent
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: true
            opacity: 1

            onStatusChanged: {
                if (root.fadeActive && root.pendingPath !== ""
                        && (status === Image.Ready || status === Image.Error))
                    fadeDelay.restart()
            }
        }
    }

    Timer {
        id: fadeDelay
        interval: 120
        onTriggered: root.startFade()
    }

    NumberAnimation {
        id: fadeAnim
        target: fadeImg
        property: "opacity"
        from: 1
        to: 0
        duration: root.fadeDuration
        easing.type: Easing.OutCubic
        onFinished: {
            root.fadeActive = false
            fadeImg.source = ""
        }
    }
}
