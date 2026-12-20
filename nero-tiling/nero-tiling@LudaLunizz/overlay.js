// The drag picture: the layout's tiles faint (60 %), the drop target strong
// (90 %), drawn above the windows.
import Clutter from "gi://Clutter";
import St from "gi://St";
import * as Main from "resource:///org/gnome/shell/ui/main.js";

const place = (a, r) => {
  a.set_position(r.x, r.y);
  a.set_size(r.width, r.height);
};

export class Overlay {
  _tiles = [];
  _key = "";
  _target = null;

  show(tiles, target) {
    const key = JSON.stringify(tiles);
    if (key !== this._key) {
      this._dropTiles();
      this._key = key;
      this._tiles = tiles.map((r) => {
        const a = new St.Widget({ style_class: "nero-tiling-tile", opacity: 153 });
        place(a, r);
        Main.uiGroup.add_child(a);
        return a;
      });
    }
    if (!this._target) {
      this._target = new St.Widget({ style_class: "nero-tiling-target", opacity: 230 });
      Main.uiGroup.add_child(this._target);
    }
    const was = this._target.visible;
    this._target.visible = !!target;
    if (target) {
      // the target slides to its new tile in 100 ms, like Tiling Shell's tile-preview-animation-time
      const last = this._targetRect;
      const same = last && last.x === target.x && last.y === target.y && last.width === target.width && last.height === target.height;
      if (!was) place(this._target, target);
      else if (!same) this._target.ease({ x: target.x, y: target.y, width: target.width, height: target.height, duration: 100, mode: Clutter.AnimationMode.EASE_OUT_QUAD });
      this._targetRect = { ...target };
      Main.uiGroup.set_child_above_sibling(this._target, null);
    }
  }

  // The snap assistant panel sa (see assistantLayout), with the small tile
  // hot (or none) lit up. Slides in over 180 ms the first time.
  showAssistant(sa, hot) {
    const key = JSON.stringify(sa.panel);
    if (key !== this._saKey) {
      this.hideAssistant();
      this._saKey = key;
      this._panel = new St.Widget({ style_class: "nero-tiling-assistant", opacity: 0 });
      place(this._panel, sa.panel);
      Main.uiGroup.add_child(this._panel);
      this._minis = sa.minis.map((m) => {
        const a = new St.Widget({ style_class: "nero-tiling-mini" });
        place(a, { ...m.rect, x: m.rect.x - sa.panel.x, y: m.rect.y - sa.panel.y });
        this._panel.add_child(a);
        return a;
      });
      this._panel.ease({ opacity: 255, duration: 180 });
    }
    Main.uiGroup.set_child_above_sibling(this._panel, null);
    sa.minis.forEach((m, i) => {
      const on = hot && m.layout === hot.layout && m.tile === hot.tile;
      if (on) this._minis[i].add_style_pseudo_class("hot");
      else this._minis[i].remove_style_pseudo_class("hot");
    });
  }

  hideTarget() {
    this._dropTiles();
    if (this._target) this._target.visible = false;
  }

  // fades out (120 ms) instead of popping away
  hideAssistant() {
    const p = this._panel;
    p?.ease({ opacity: 0, duration: 120, onStopped: () => p.destroy() });
    this._panel = null;
    this._minis = [];
    this._saKey = "";
  }

  hide() {
    this._targetRect = null;
    this.hideAssistant();
    this._dropTiles();
    this._target?.destroy();
    this._target = null;
  }

  _dropTiles() {
    this._tiles.forEach((a) => a.destroy());
    this._tiles = [];
    this._key = "";
  }
}
