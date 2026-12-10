mod api;
mod emulator;
mod fightcade;
pub mod ggpo;
mod quark_proxy;

use gtk::gio;
use gtk::gio::prelude::*;
use gtk::prelude::*;
use gtk::{
    Application, ApplicationWindow, Box as GtkBox, Button, CheckButton, Entry, FileChooserAction,
    FileChooserNative, HeaderBar, Label, ListBox, ListBoxRow, Orientation, Paned, PopoverMenuBar,
    ScrolledWindow, SearchEntry, Stack, StackSwitcher, TextBuffer, TextView,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::Duration;

const MAX_ROM_PATHS: usize = 21;

fn main() {
    let app = Application::builder()
        .application_id("io.github.nerymartins.FightcadeNative")
        .build();

    app.connect_activate(build_ui);
    app.run();
}

fn build_ui(app: &Application) {
    let emulator_process = Rc::new(RefCell::new(None));
    let rom_directories = Rc::new(RefCell::new(load_rom_directories()));
    let window = ApplicationWindow::builder()
        .application(app)
        .title("Fightcade")
        .default_width(1024)
        .default_height(768)
        .build();

    let root = GtkBox::new(Orientation::Vertical, 0);
    let header = HeaderBar::new();
    let rom_status = Label::new(None);
    rom_status.add_css_class("dim-label");
    update_rom_status(&rom_status, &rom_directories.borrow());
    header.pack_end(&rom_status);

    let menu_model = gio::Menu::new();
    let file_menu = gio::Menu::new();
    file_menu.append(Some("Sair"), Some("win.exit"));
    menu_model.append_submenu(Some("Arquivo"), &file_menu);

    let game_menu = gio::Menu::new();
    game_menu.append(Some("Lobby"), Some("win.show-lobby"));
    menu_model.append_submenu(Some("Jogo"), &game_menu);

    let view_menu = gio::Menu::new();
    view_menu.append(Some("Lobby"), Some("win.show-lobby"));
    view_menu.append(Some("Replays"), Some("win.show-replays"));
    view_menu.append(Some("Perfil"), Some("win.show-profile"));
    view_menu.append(Some("Ranking"), Some("win.show-rankings"));
    menu_model.append_submenu(Some("Exibir"), &view_menu);

    let emulator_menu = gio::Menu::new();
    let rom_menu = gio::Menu::new();
    rom_menu.append(
        Some("Configurar caminhos de ROM…"),
        Some("win.configure-rom-paths"),
    );
    emulator_menu.append_submenu(Some("ROMs"), &rom_menu);
    menu_model.append_submenu(Some("Emulador"), &emulator_menu);

    let help_menu = gio::Menu::new();
    help_menu.append(Some("Sobre Fightcade Native"), Some("win.about"));
    menu_model.append_submenu(Some("Ajuda"), &help_menu);
    let menu_bar = PopoverMenuBar::from_model(Some(&menu_model));

    let stack = Stack::new();
    let switcher = StackSwitcher::new();
    switcher.set_stack(Some(&stack));
    header.set_title_widget(Some(&switcher));

    stack.add_titled(
        &build_online_page(emulator_process.clone(), rom_directories.clone()),
        Some("lobby"),
        "Lobby",
    );
    stack.add_titled(&build_replays_page(), Some("replays"), "Replays");
    stack.add_titled(&build_player_page(), Some("player"), "Perfil");
    stack.add_titled(&build_rankings_page(), Some("rankings"), "Ranking");
    stack.set_visible_child_name("lobby");

    let window_for_exit = window.clone();
    add_window_action(&window, "exit", move || window_for_exit.close());
    for (action_name, page_name) in [
        ("show-lobby", "lobby"),
        ("show-replays", "replays"),
        ("show-profile", "player"),
        ("show-rankings", "rankings"),
    ] {
        let stack = stack.clone();
        add_window_action(&window, action_name, move || {
            stack.set_visible_child_name(page_name);
        });
    }

    let parent_for_rom_dialog = window.clone();
    let directories_for_rom_dialog = rom_directories.clone();
    let status_for_rom_dialog = rom_status.clone();
    add_window_action(&window, "configure-rom-paths", move || {
        show_rom_paths_dialog(
            &parent_for_rom_dialog,
            directories_for_rom_dialog.clone(),
            status_for_rom_dialog.clone(),
        );
    });

    let parent_for_about = window.clone();
    add_window_action(&window, "about", move || {
        let about = gtk::AboutDialog::builder()
            .transient_for(&parent_for_about)
            .modal(true)
            .program_name("Fightcade Native")
            .version(env!("CARGO_PKG_VERSION"))
            .comments("Cliente Linux nativo para o Fightcade.")
            .build();
        about.present();
    });

    root.append(&header);
    root.append(&menu_bar);
    root.append(&stack);
    window.set_child(Some(&root));
    let emulator_process_on_close = emulator_process.clone();
    window.connect_close_request(move |_| {
        if let Some(mut child) = emulator_process_on_close.borrow_mut().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        gtk::glib::Propagation::Proceed
    });
    window.present();
}

fn add_window_action<F>(window: &ApplicationWindow, name: &str, callback: F)
where
    F: Fn() + 'static,
{
    let action = gio::SimpleAction::new(name, None);
    action.connect_activate(move |_, _| callback());
    window.add_action(&action);
}

fn rom_settings_file() -> io::Result<PathBuf> {
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "XDG_CONFIG_HOME and HOME are both unset",
            )
        })?;
    Ok(config_dir.join("fightcade-native").join("rom-paths"))
}

fn legacy_rom_settings_file() -> io::Result<PathBuf> {
    let mut path = rom_settings_file()?;
    path.set_file_name("rom-directory");
    Ok(path)
}

fn load_rom_directories() -> Vec<PathBuf> {
    if let Some(path) = std::env::var_os("FC2_FBNEO_ROM_PATH") {
        return vec![PathBuf::from(path)];
    }

    let settings_file = match rom_settings_file().and_then(|path| match fs::read_to_string(&path) {
        Ok(contents) => Ok(contents),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let legacy_path = legacy_rom_settings_file()?;
            fs::read_to_string(legacy_path)
        }
        Err(error) => Err(error),
    }) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            eprintln!("Não foi possível ler as configurações de ROMs: {error}");
            return Vec::new();
        }
    };
    parse_rom_directories(&settings_file)
}

fn parse_rom_directories(contents: &str) -> Vec<PathBuf> {
    contents
        .lines()
        .filter(|path| !path.trim().is_empty())
        .map(PathBuf::from)
        .collect()
}

fn serialize_rom_directories(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n")
}

fn save_rom_directories(paths: &[PathBuf]) -> io::Result<()> {
    if paths.len() > MAX_ROM_PATHS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "O FBNeo aceita no máximo 21 caminhos de ROM.",
        ));
    }
    if let Some(path) = paths.iter().find(|path| !path.is_dir()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("A pasta não existe: {}", path.display()),
        ));
    }
    if paths
        .iter()
        .any(|path| path.to_string_lossy().contains('\n'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Um caminho contém uma quebra de linha e não pode ser salvo.",
        ));
    }

    let settings_file = rom_settings_file()?;
    let parent = settings_file.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Caminho de configuração de ROMs inválido",
        )
    })?;
    fs::create_dir_all(parent)?;
    fs::write(settings_file, serialize_rom_directories(paths))
}

fn update_rom_status(label: &Label, paths: &[PathBuf]) {
    let missing = paths.iter().filter(|path| !path.is_dir()).count();
    match (paths.len(), missing) {
        (0, _) => {
            label.set_text("ROMs: pastas padrão do FBNeo");
            label.set_tooltip_text(Some(
                "O FBNeo usará os diretórios padrão em sua pasta de dados.",
            ));
        }
        (_, 0) => {
            label.set_text(&format!("ROMs: {} pastas", paths.len()));
            label.set_tooltip_text(Some(
                paths
                    .iter()
                    .map(|path| path.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("\n")
                    .as_str(),
            ));
        }
        (_, missing) => {
            label.set_text(&format!(
                "ROMs: {} pastas ({} ausentes)",
                paths.len(),
                missing
            ));
            label.set_tooltip_text(Some(
                paths
                    .iter()
                    .filter(|path| !path.is_dir())
                    .map(|path| path.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("\n")
                    .as_str(),
            ));
        }
    }
}

fn show_rom_paths_dialog(
    parent: &ApplicationWindow,
    directories: Rc<RefCell<Vec<PathBuf>>>,
    rom_status: Label,
) {
    let dialog = gtk::Dialog::builder()
        .title("Configurar caminhos de ROM")
        .transient_for(parent)
        .modal(true)
        .default_width(760)
        .default_height(520)
        .build();
    dialog.add_button("Cancelar", gtk::ResponseType::Cancel);
    dialog.add_button("Salvar", gtk::ResponseType::Accept);

    let content = dialog.content_area();
    content.set_spacing(10);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let description = Label::new(Some(
        "Adicione as pastas de ROMs do FBNeo. Cada caminho pode apontar para uma pasta por sistema.",
    ));
    description.set_wrap(true);
    description.set_xalign(0.0);
    content.append(&description);

    let path_list = GtkBox::new(Orientation::Vertical, 6);
    let scroll = ScrolledWindow::builder()
        .vexpand(true)
        .min_content_height(260)
        .child(&path_list)
        .build();
    content.append(&scroll);

    let error = Label::new(None);
    error.add_css_class("error");
    error.set_wrap(true);
    error.set_xalign(0.0);
    error.set_visible(false);
    content.append(&error);

    let entries = Rc::new(RefCell::new(Vec::new()));
    let next_id = Rc::new(Cell::new(0));
    for path in directories.borrow().iter() {
        add_rom_path_row(
            &path_list,
            &entries,
            &next_id,
            dialog.clone().upcast(),
            Some(path),
        );
    }
    if entries.borrow().is_empty() {
        add_rom_path_row(
            &path_list,
            &entries,
            &next_id,
            dialog.clone().upcast(),
            None,
        );
    }

    let add_path = Button::with_label("Adicionar pasta…");
    let path_list_for_add = path_list.clone();
    let entries_for_add = entries.clone();
    let next_id_for_add = next_id.clone();
    let dialog_for_add = dialog.clone();
    let error_for_add = error.clone();
    add_path.connect_clicked(move |_| {
        if entries_for_add.borrow().len() >= MAX_ROM_PATHS {
            error_for_add.set_text("O FBNeo aceita no máximo 21 caminhos de ROM.");
            error_for_add.set_visible(true);
            return;
        }
        add_rom_path_row(
            &path_list_for_add,
            &entries_for_add,
            &next_id_for_add,
            dialog_for_add.clone().upcast(),
            None,
        );
    });
    content.append(&add_path);

    let entries_for_save = entries.clone();
    let directories_for_save = directories.clone();
    let error_for_save = error.clone();
    dialog.connect_response(move |dialog, response| {
        if response != gtk::ResponseType::Accept {
            dialog.close();
            return;
        }
        let selected = entries_for_save
            .borrow()
            .iter()
            .map(|(_, entry)| entry.text().trim().to_owned())
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        match save_rom_directories(&selected) {
            Ok(()) => {
                *directories_for_save.borrow_mut() = selected;
                update_rom_status(&rom_status, &directories_for_save.borrow());
                dialog.close();
            }
            Err(error) => {
                error_for_save.set_text(&error.to_string());
                error_for_save.set_visible(true);
            }
        }
    });
    dialog.present();
}

fn add_rom_path_row(
    path_list: &GtkBox,
    entries: &Rc<RefCell<Vec<(u64, Entry)>>>,
    next_id: &Rc<Cell<u64>>,
    parent: gtk::Window,
    initial_path: Option<&Path>,
) {
    let id = next_id.get();
    next_id.set(id + 1);
    let row = GtkBox::new(Orientation::Horizontal, 6);
    let entry = Entry::new();
    entry.set_hexpand(true);
    entry.set_placeholder_text(Some("/caminho/para/ROMs"));
    if let Some(path) = initial_path {
        entry.set_text(&path.to_string_lossy());
    }

    let browse = Button::with_label("Procurar…");
    let entry_for_browse = entry.clone();
    let parent_for_browse = parent.clone();
    browse.connect_clicked(move |_| {
        let chooser = FileChooserNative::new(
            Some("Selecionar pasta de ROMs"),
            Some(&parent_for_browse),
            FileChooserAction::SelectFolder,
            Some("Selecionar"),
            Some("Cancelar"),
        );
        let current_path = PathBuf::from(entry_for_browse.text().trim());
        if current_path.is_dir() {
            let folder = gio::File::for_path(current_path);
            if let Err(error) = chooser.set_current_folder(Some(&folder)) {
                eprintln!("Não foi possível abrir a pasta de ROMs atual: {error}");
            }
        }
        let entry = entry_for_browse.clone();
        chooser.connect_response(move |chooser, response| {
            if response == gtk::ResponseType::Accept {
                if let Some(path) = chooser.file().and_then(|file| file.path()) {
                    entry.set_text(&path.to_string_lossy());
                }
            }
            chooser.destroy();
        });
        chooser.show();
    });

    let remove = Button::with_label("Remover");
    let entries_for_remove = entries.clone();
    remove.connect_clicked(move |button| {
        entries_for_remove
            .borrow_mut()
            .retain(|(entry_id, _)| *entry_id != id);
        if let Some(row) = button.parent() {
            if let Some(parent) = row.parent() {
                if let Ok(container) = parent.downcast::<GtkBox>() {
                    container.remove(&row);
                }
            }
        }
    });

    row.append(&entry);
    row.append(&browse);
    row.append(&remove);
    path_list.append(&row);
    entries.borrow_mut().push((id, entry));
}

fn build_replays_page() -> GtkBox {
    let (page, output, button, _) = build_page(
        "Replays recentes",
        "Consulte replays públicos do Fightcade.",
        "Carregar replays",
        None,
    );
    button.connect_clicked(move |button| {
        let output = output.clone();
        start_request(output, button.clone(), || {
            api::recent_replays(20).map_err(|error| error.to_string())
        });
    });
    page
}

fn build_player_page() -> GtkBox {
    let (page, output, button, entry) = build_page(
        "Perfil público",
        "Pesquise estatísticas públicas por nome de jogador.",
        "Buscar jogador",
        Some("Nome do jogador"),
    );
    let entry = entry.expect("player page has a search entry");
    button.connect_clicked(move |button| {
        let username = entry.text().trim().to_owned();
        let output = output.clone();
        if username.is_empty() {
            output.set_text("Digite um nome de jogador.");
            return;
        }
        start_request(output, button.clone(), move || {
            api::player_profile(&username).map_err(|error| error.to_string())
        });
    });
    page
}

fn build_rankings_page() -> GtkBox {
    let (page, output, button, entry) = build_page(
        "Rankings",
        "Pesquise a classificação pública por identificador de jogo (por exemplo, sfiii3n).",
        "Carregar ranking",
        Some("ID do jogo (ex.: sfiii3n)"),
    );
    let entry = entry.expect("rankings page has a search entry");
    entry.set_text("sfiii3n");
    button.connect_clicked(move |button| {
        let game_id = entry.text().trim().to_owned();
        let output = output.clone();
        if game_id.is_empty() {
            output.set_text("Digite o identificador de um jogo.");
            return;
        }
        start_request(output, button.clone(), move || {
            api::rankings(&game_id, 20).map_err(|error| error.to_string())
        });
    });
    page
}

fn build_online_page(
    emulator_process: Rc<RefCell<Option<std::process::Child>>>,
    rom_directories: Rc<RefCell<Vec<PathBuf>>>,
) -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 12);
    page.set_margin_top(12);
    page.set_margin_bottom(12);
    page.set_margin_start(12);
    page.set_margin_end(12);

    let account_bar = GtkBox::new(Orientation::Horizontal, 8);
    account_bar.add_css_class("toolbar");

    let username = Entry::new();
    username.set_placeholder_text(Some("Nome de usuário Fightcade"));
    username.set_max_length(64);
    username.set_width_chars(18);

    let password = Entry::new();
    password.set_placeholder_text(Some("Senha"));
    password.set_visibility(false);
    password.set_input_purpose(gtk::InputPurpose::Password);
    password.set_width_chars(16);

    let connect = Button::with_label("Entrar");
    let disconnect = Button::with_label("Sair");
    disconnect.set_sensitive(false);
    let connection_status = Label::new(Some("Desconectado"));
    connection_status.add_css_class("dim-label");
    connection_status.set_hexpand(true);
    connection_status.set_xalign(1.0);

    account_bar.append(&username);
    account_bar.append(&password);
    account_bar.append(&connect);
    account_bar.append(&disconnect);
    account_bar.append(&connection_status);

    let browser = Paned::new(Orientation::Horizontal);
    browser.set_vexpand(true);
    browser.set_wide_handle(true);

    let room_sidebar = GtkBox::new(Orientation::Vertical, 8);
    room_sidebar.set_size_request(260, -1);
    let room_heading = Label::new(Some("Salas"));
    room_heading.add_css_class("title-2");
    room_heading.set_halign(gtk::Align::Start);
    let room_search = SearchEntry::new();
    room_search.set_placeholder_text(Some("Buscar jogo ou sala"));
    let room_count = Label::new(Some("Entre para carregar as salas"));
    room_count.add_css_class("dim-label");
    room_count.set_halign(gtk::Align::Start);
    let room_list = ListBox::new();
    room_list.set_selection_mode(gtk::SelectionMode::Single);
    room_list.add_css_class("navigation-sidebar");
    let room_scroll = ScrolledWindow::builder()
        .vexpand(true)
        .child(&room_list)
        .build();
    room_sidebar.append(&room_heading);
    room_sidebar.append(&room_search);
    room_sidebar.append(&room_count);
    room_sidebar.append(&room_scroll);
    browser.set_start_child(Some(&room_sidebar));
    browser.set_resize_start_child(false);
    browser.set_shrink_start_child(false);
    browser.set_position(270);

    let room_panel = GtkBox::new(Orientation::Vertical, 8);
    room_panel.set_margin_start(12);
    let room_header = GtkBox::new(Orientation::Horizontal, 12);
    let room_title = Label::new(Some("Selecione uma sala"));
    room_title.add_css_class("title-2");
    room_title.set_halign(gtk::Align::Start);
    room_title.set_hexpand(true);
    let join = Button::with_label("Entrar na sala");
    join.set_sensitive(false);
    let away = CheckButton::with_label("Ausente");
    away.set_sensitive(false);
    room_header.append(&room_title);
    room_header.append(&away);
    room_header.append(&join);

    let room_details = Label::new(Some("As salas e os jogadores aparecerão aqui."));
    room_details.add_css_class("dim-label");
    room_details.set_halign(gtk::Align::Start);
    room_details.set_wrap(true);

    let room_content = Paned::new(Orientation::Horizontal);
    room_content.set_vexpand(true);
    room_content.set_wide_handle(true);

    let chat_panel = GtkBox::new(Orientation::Vertical, 6);
    let chat_heading = Label::new(Some("Conversa da sala"));
    chat_heading.add_css_class("heading");
    chat_heading.set_halign(gtk::Align::Start);
    let chat_view = TextView::new();
    chat_view.set_editable(false);
    chat_view.set_cursor_visible(false);
    chat_view.set_wrap_mode(gtk::WrapMode::WordChar);
    let chat_buffer = chat_view.buffer();
    chat_buffer.set_text("Entre em uma sala para conversar.");
    let chat_scroll = ScrolledWindow::builder()
        .vexpand(true)
        .child(&chat_view)
        .build();
    let chat_controls = GtkBox::new(Orientation::Horizontal, 6);
    let chat_entry = Entry::new();
    chat_entry.set_placeholder_text(Some("Escreva no canal"));
    chat_entry.set_hexpand(true);
    chat_entry.set_sensitive(false);
    let send_chat = Button::with_label("Enviar");
    send_chat.set_sensitive(false);
    chat_controls.append(&chat_entry);
    chat_controls.append(&send_chat);
    chat_panel.append(&chat_heading);
    chat_panel.append(&chat_scroll);
    chat_panel.append(&chat_controls);
    room_content.set_start_child(Some(&chat_panel));
    room_content.set_resize_start_child(true);
    room_content.set_shrink_start_child(false);
    room_content.set_position(600);

    let player_panel = GtkBox::new(Orientation::Vertical, 6);
    player_panel.set_size_request(220, -1);
    let player_heading = Label::new(Some("Jogadores"));
    player_heading.add_css_class("heading");
    player_heading.set_halign(gtk::Align::Start);
    let player_list = ListBox::new();
    player_list.set_selection_mode(gtk::SelectionMode::Single);
    let player_scroll = ScrolledWindow::builder()
        .vexpand(true)
        .child(&player_list)
        .build();
    let opponent = Entry::new();
    opponent.set_placeholder_text(Some("Nome do oponente"));
    let ranked = CheckButton::with_label("Ranked");
    let challenge = Button::with_label("Desafiar");
    let accept = Button::with_label("Aceitar desafio");
    challenge.set_sensitive(false);
    accept.set_sensitive(false);
    let challenge_status = Label::new(Some("Nenhum desafio recebido."));
    challenge_status.set_wrap(true);
    challenge_status.set_halign(gtk::Align::Start);
    player_panel.append(&player_heading);
    player_panel.append(&player_scroll);
    player_panel.append(&opponent);
    player_panel.append(&ranked);
    player_panel.append(&challenge);
    player_panel.append(&challenge_status);
    player_panel.append(&accept);
    room_content.set_end_child(Some(&player_panel));

    room_panel.append(&room_header);
    room_panel.append(&room_details);
    room_panel.append(&room_content);
    browser.set_end_child(Some(&room_panel));

    let output = Label::new(Some(
        "Entre com sua conta Fightcade para carregar o lobby. A senha não é salva.",
    ));
    output.set_wrap(true);
    output.set_selectable(true);
    output.set_halign(gtk::Align::Start);
    output.add_css_class("dim-label");

    page.append(&account_bar);
    page.append(&browser);
    page.append(&output);

    let channel_data = Rc::new(RefCell::new(Vec::<fightcade::Channel>::new()));
    let visible_channels = Rc::new(RefCell::new(Vec::<fightcade::Channel>::new()));
    let selected_channel = Rc::new(RefCell::new(None::<String>));
    let joined_channels = Rc::new(RefCell::new(HashSet::<String>::new()));
    let users_by_channel = Rc::new(RefCell::new(HashMap::<String, Vec<String>>::new()));
    let chat_history = Rc::new(RefCell::new(HashMap::<String, Vec<String>>::new()));
    let visible_users = Rc::new(RefCell::new(Vec::<String>::new()));
    let is_connected = Rc::new(Cell::new(false));
    let lobby_sender = Rc::new(RefCell::new(None));
    let pending_challenge = Rc::new(RefCell::new(None));

    let visible_channels_for_search = visible_channels.clone();
    let channel_data_for_search = channel_data.clone();
    let room_list_for_search = room_list.clone();
    let room_count_for_search = room_count.clone();
    room_search.connect_search_changed(move |search| {
        let filtered = populate_channel_list(
            &room_list_for_search,
            &channel_data_for_search.borrow(),
            &search.text(),
        );
        room_count_for_search.set_text(&format!("{} salas", filtered.len()));
        *visible_channels_for_search.borrow_mut() = filtered;
    });

    let selected_for_room_row = selected_channel.clone();
    let visible_for_room_row = visible_channels.clone();
    let details_for_room_row = room_details.clone();
    let title_for_room_row = room_title.clone();
    let joined_for_room_row = joined_channels.clone();
    let connected_for_room_row = is_connected.clone();
    let room_controls = RoomControlWidgets {
        join: join.clone(),
        chat_entry: chat_entry.clone(),
        send_chat: send_chat.clone(),
        challenge: challenge.clone(),
        away: away.clone(),
        opponent: opponent.clone(),
    };
    let room_controls_for_room_row = room_controls.clone();
    let users_for_room_row = users_by_channel.clone();
    let visible_users_for_room_row = visible_users.clone();
    let player_list_for_room_row = player_list.clone();
    let chat_history_for_room_row = chat_history.clone();
    let chat_buffer_for_room_row = chat_buffer.clone();
    room_list.connect_row_selected(move |_, row| {
        let channel = row.and_then(|row| {
            visible_for_room_row
                .borrow()
                .get(row.index() as usize)
                .cloned()
        });
        *selected_for_room_row.borrow_mut() = channel.as_ref().map(|channel| channel.name.clone());
        if let Some(channel) = channel {
            title_for_room_row.set_text(&channel.title);
            details_for_room_row.set_text(&format_channel_details(&channel));
            let users = users_for_room_row
                .borrow()
                .get(&channel.name)
                .cloned()
                .unwrap_or_default();
            *visible_users_for_room_row.borrow_mut() =
                populate_user_list(&player_list_for_room_row, &users);
            let messages = chat_history_for_room_row
                .borrow()
                .get(&channel.name)
                .cloned()
                .unwrap_or_default();
            let chat_text = if messages.is_empty() {
                "Entre na sala para começar a conversar.".to_owned()
            } else {
                messages.join("\n")
            };
            chat_buffer_for_room_row.set_text(&chat_text);
        } else {
            title_for_room_row.set_text("Selecione uma sala");
            details_for_room_row.set_text("As salas e os jogadores aparecerão aqui.");
            visible_users_for_room_row.borrow_mut().clear();
            populate_user_list(&player_list_for_room_row, &[]);
            chat_buffer_for_room_row.set_text("Entre em uma sala para conversar.");
        }
        update_room_controls(
            selected_for_room_row.borrow().as_deref(),
            connected_for_room_row.get(),
            &joined_for_room_row.borrow(),
            &room_controls_for_room_row,
        );
    });

    let opponent_for_changed = opponent.clone();
    let challenge_for_changed = challenge.clone();
    let selected_for_changed = selected_channel.clone();
    let joined_for_changed = joined_channels.clone();
    let connected_for_changed = is_connected.clone();
    opponent.connect_changed(move |_| {
        let joined = selected_for_changed
            .borrow()
            .as_ref()
            .is_some_and(|channel| joined_for_changed.borrow().contains(channel));
        challenge_for_changed.set_sensitive(
            connected_for_changed.get() && joined && !opponent_for_changed.text().trim().is_empty(),
        );
    });

    let visible_users_for_selection = visible_users.clone();
    let opponent_for_selection = opponent.clone();
    player_list.connect_row_selected(move |_, row| {
        if let Some(username) = row.and_then(|row| {
            visible_users_for_selection
                .borrow()
                .get(row.index() as usize)
                .cloned()
        }) {
            opponent_for_selection.set_text(&username);
        }
    });

    let username_for_click = username.clone();
    let password_for_click = password.clone();
    let output_for_click = output.clone();
    let disconnect_for_connect = disconnect.clone();
    let accept_for_connect = accept.clone();
    let challenge_status_for_connect = challenge_status.clone();
    let lobby_sender_for_connect = lobby_sender.clone();
    let pending_for_connect = pending_challenge.clone();
    let channel_data_for_connect = channel_data.clone();
    let visible_channels_for_connect = visible_channels.clone();
    let room_list_for_connect = room_list.clone();
    let room_search_for_connect = room_search.clone();
    let room_count_for_connect = room_count.clone();
    let connected_for_connect = is_connected.clone();
    let connection_status_for_connect = connection_status.clone();
    let selected_for_connect = selected_channel.clone();
    let joined_for_connect = joined_channels.clone();
    let users_for_connect = users_by_channel.clone();
    let histories_for_connect = chat_history.clone();
    let visible_users_for_connect = visible_users.clone();
    let player_list_for_connect = player_list.clone();
    let chat_buffer_for_connect = chat_buffer.clone();
    let room_controls_for_connect = room_controls.clone();
    let rom_directories_for_connect = rom_directories.clone();
    connect.connect_clicked(move |button| {
        let username = username_for_click.text().trim().to_owned();
        let password = password_for_click.text().to_string();
        if username.is_empty() || password.is_empty() {
            output_for_click.set_text("Informe usuário e senha.");
            return;
        }
        if lobby_sender_for_connect.borrow().is_some() {
            output_for_click.set_text("Já existe uma conexão com o lobby.");
            return;
        }
        password_for_click.set_text("");
        button.set_sensitive(false);
        output_for_click.set_text("Autenticando e conectando ao lobby...");
        let (command_sender, command_receiver) = tokio::sync::mpsc::unbounded_channel();
        let (event_sender, event_receiver) = mpsc::channel();
        *lobby_sender_for_connect.borrow_mut() = Some(command_sender);

        let event_sender_for_thread = event_sender.clone();
        thread::spawn(move || {
            let result = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    runtime.block_on(fightcade::run_lobby(
                        &username,
                        &password,
                        command_receiver,
                        event_sender_for_thread.clone(),
                    ))
                });
            if let Err(error) = result {
                let _ = event_sender_for_thread.send(fightcade::LobbyEvent::Error(error));
            }
        });

        let event_sender_for_peer = event_sender.clone();
        let output = output_for_click.clone();
        let disconnect = disconnect_for_connect.clone();
        let accept = accept_for_connect.clone();
        let challenge_status = challenge_status_for_connect.clone();
        let lobby_sender = lobby_sender_for_connect.clone();
        let pending_challenge = pending_for_connect.clone();
        let connect_button = button.clone();
        let channel_data = channel_data_for_connect.clone();
        let visible_channels = visible_channels_for_connect.clone();
        let room_list = room_list_for_connect.clone();
        let room_search = room_search_for_connect.clone();
        let room_count = room_count_for_connect.clone();
        let is_connected = connected_for_connect.clone();
        let connection_status = connection_status_for_connect.clone();
        let selected_channel = selected_for_connect.clone();
        let joined_channels = joined_for_connect.clone();
        let users_by_channel = users_for_connect.clone();
        let chat_history = histories_for_connect.clone();
        let visible_users = visible_users_for_connect.clone();
        let player_list = player_list_for_connect.clone();
        let chat_buffer = chat_buffer_for_connect.clone();
        let room_controls = room_controls_for_connect.clone();
        let username_entry = username_for_click.clone();
        let password_entry = password_for_click.clone();
        let emulator_process = emulator_process.clone();
        let rom_directories = rom_directories_for_connect.clone();
        gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
            match event_receiver.try_recv() {
                Ok(fightcade::LobbyEvent::Connected {
                    username,
                    channels: available_channels,
                }) => {
                    let filtered = populate_channel_list(
                        &room_list,
                        &available_channels,
                        &room_search.text(),
                    );
                    room_count.set_text(&format!("{} salas", filtered.len()));
                    *channel_data.borrow_mut() = available_channels;
                    *visible_channels.borrow_mut() = filtered;
                    is_connected.set(true);
                    username_entry.set_sensitive(false);
                    password_entry.set_sensitive(false);
                    connect_button.set_sensitive(false);
                    disconnect.set_sensitive(true);
                    connection_status.set_text(&format!("Conectado: {username}"));
                    output.set_text("Lobby conectado. Escolha uma sala para entrar.");
                    update_room_controls(
                        selected_channel.borrow().as_deref(),
                        true,
                        &joined_channels.borrow(),
                        &room_controls,
                    );
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::Notice(message)) => {
                    output.set_text(&message);
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::ChannelJoined { channel, users }) => {
                    joined_channels.borrow_mut().insert(channel.clone());
                    users_by_channel
                        .borrow_mut()
                        .insert(channel.clone(), users.clone());
                    if selected_channel.borrow().as_deref() == Some(channel.as_str()) {
                        *visible_users.borrow_mut() = populate_user_list(&player_list, &users);
                        update_room_controls(
                            Some(&channel),
                            is_connected.get(),
                            &joined_channels.borrow(),
                            &room_controls,
                        );
                    }
                    output.set_text(&format!("Você entrou na sala {channel}."));
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::ChannelLeft(channel)) => {
                    joined_channels.borrow_mut().remove(&channel);
                    users_by_channel.borrow_mut().remove(&channel);
                    if selected_channel.borrow().as_deref() == Some(channel.as_str()) {
                        visible_users.borrow_mut().clear();
                        populate_user_list(&player_list, &[]);
                        update_room_controls(
                            Some(&channel),
                            is_connected.get(),
                            &joined_channels.borrow(),
                            &room_controls,
                        );
                    }
                    output.set_text(&format!("Você saiu da sala {channel}."));
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::UserJoined { channel, username }) => {
                    let mut users = users_by_channel.borrow_mut();
                    let channel_users = users.entry(channel.clone()).or_default();
                    if !channel_users
                        .iter()
                        .any(|user| user.eq_ignore_ascii_case(&username))
                    {
                        channel_users.push(username.clone());
                        channel_users.sort_by_key(|user| user.to_lowercase());
                    }
                    if selected_channel.borrow().as_deref() == Some(channel.as_str()) {
                        *visible_users.borrow_mut() =
                            populate_user_list(&player_list, channel_users);
                    }
                    drop(users);
                    output.set_text(&format!("{username} entrou na sala {channel}."));
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::UserLeft { channel, username }) => {
                    if let Some(users) = users_by_channel.borrow_mut().get_mut(&channel) {
                        users.retain(|user| !user.eq_ignore_ascii_case(&username));
                        if selected_channel.borrow().as_deref() == Some(channel.as_str()) {
                            *visible_users.borrow_mut() = populate_user_list(&player_list, users);
                        }
                    }
                    output.set_text(&format!("{username} saiu da sala {channel}."));
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::ChatMessage {
                    channel,
                    username,
                    text,
                }) => {
                    let message = format!("{username}: {text}");
                    let mut histories = chat_history.borrow_mut();
                    let messages = histories.entry(channel.clone()).or_default();
                    if messages.len() == 500 {
                        messages.remove(0);
                    }
                    messages.push(message.clone());
                    if selected_channel.borrow().as_deref() == Some(channel.as_str()) {
                        append_chat_message(&chat_buffer, &message);
                    }
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::IncomingChallenge(incoming)) => {
                    challenge_status.set_text(&format!(
                        "{} desafiou você na sala {}{}.",
                        incoming.opponent,
                        incoming.channel,
                        if incoming.ranked { " (ranked)" } else { "" }
                    ));
                    *pending_challenge.borrow_mut() = Some(incoming);
                    accept.set_sensitive(true);
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::MatchStarted(start)) => {
                    let mode = if start.ranked { "ranked" } else { "casual" };
                    let token_status = if start.has_token() {
                        "token recebido"
                    } else {
                        "sem token de sessão"
                    };
                    output.set_text(&format!(
                        "Partida iniciada ({mode}): {} ({}) — quark {}, jogador {}, porta {}, delay {} ({token_status}). \
                         Negociando a conexão UDP com o oponente.",
                        start.channel,
                        start.game_id,
                        start.quark_id,
                        start.player_id,
                        start
                            .port
                            .map(|port| port.to_string())
                            .unwrap_or_else(|| "desconhecida".to_owned()),
                        start
                            .delay
                            .map(|delay| delay.to_string())
                            .unwrap_or_else(|| "desconhecido".to_owned())
                    ));
                    let peer_events = event_sender_for_peer.clone();
                    thread::spawn(move || {
                        let Some(server_port) = start.port else {
                            let _ = peer_events.send(fightcade::LobbyEvent::PeerError(
                                "O servidor não informou a porta de netplay.".to_owned(),
                            ));
                            return;
                        };
                        let result = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .map_err(|error| error.to_string())
                            .and_then(|runtime| {
                                runtime.block_on(quark_proxy::discover_peer(
                                    &start.quark_id,
                                    start.player_id,
                                    server_port,
                                ))
                            })
                            .and_then(|route| start.quark_direct_command(route.local_port, route.peer));
                        match result {
                            Ok(command) => {
                                let _ = peer_events.send(fightcade::LobbyEvent::PeerReady(command));
                            }
                            Err(error) => {
                                let _ = peer_events.send(fightcade::LobbyEvent::PeerError(error));
                            }
                        }
                    });
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::PeerReady(command)) => {
                    let running = {
                        let mut child = emulator_process.borrow_mut();
                        emulator::is_running(&mut child)
                    };
                    match running {
                        Ok(true) => output.set_text(
                            "A rota de rede foi negociada, mas já existe um FBNeo em execução.",
                        ),
                        Ok(false) => {
                            let rom_directories = rom_directories.borrow().clone();
                            match emulator::launch_fbneo(&command, &rom_directories) {
                            Ok(child) => {
                                *emulator_process.borrow_mut() = Some(child);
                                output.set_text(
                                    "Rota UDP pronta. Iniciando o FBNeo nativo com GGPO...",
                                );
                            }
                            Err(error) => output.set_text(&format!(
                                "A rota UDP foi negociada, mas não foi possível iniciar o FBNeo: {error}"
                            )),
                            }
                        }
                        Err(error) => output.set_text(&format!(
                            "Não foi possível verificar o FBNeo em execução: {error}"
                        )),
                    }
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::PeerError(error)) => {
                    output.set_text(&format!(
                        "A partida foi negociada, mas a conexão UDP falhou: {error}"
                    ));
                    gtk::glib::ControlFlow::Continue
                }
                Ok(fightcade::LobbyEvent::Error(error)) => {
                    output.set_text(&format!("Falha no lobby: {error}"));
                    *lobby_sender.borrow_mut() = None;
                    is_connected.set(false);
                    joined_channels.borrow_mut().clear();
                    users_by_channel.borrow_mut().clear();
                    visible_users.borrow_mut().clear();
                    populate_user_list(&player_list, &[]);
                    connection_status.set_text("Desconectado");
                    disconnect.set_sensitive(false);
                    username_entry.set_sensitive(true);
                    password_entry.set_sensitive(true);
                    connect_button.set_sensitive(true);
                    accept.set_sensitive(false);
                    update_room_controls(
                        selected_channel.borrow().as_deref(),
                        false,
                        &joined_channels.borrow(),
                        &room_controls,
                    );
                    gtk::glib::ControlFlow::Break
                }
                Ok(fightcade::LobbyEvent::Disconnected) => {
                    output.set_text("Desconectado do lobby.");
                    *lobby_sender.borrow_mut() = None;
                    is_connected.set(false);
                    joined_channels.borrow_mut().clear();
                    users_by_channel.borrow_mut().clear();
                    visible_users.borrow_mut().clear();
                    populate_user_list(&player_list, &[]);
                    connection_status.set_text("Desconectado");
                    disconnect.set_sensitive(false);
                    username_entry.set_sensitive(true);
                    password_entry.set_sensitive(true);
                    connect_button.set_sensitive(true);
                    accept.set_sensitive(false);
                    update_room_controls(
                        selected_channel.borrow().as_deref(),
                        false,
                        &joined_channels.borrow(),
                        &room_controls,
                    );
                    gtk::glib::ControlFlow::Break
                }
                Err(TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
                Err(TryRecvError::Disconnected) => {
                    output.set_text("A conexão do lobby terminou sem notificação.");
                    *lobby_sender.borrow_mut() = None;
                    is_connected.set(false);
                    joined_channels.borrow_mut().clear();
                    users_by_channel.borrow_mut().clear();
                    visible_users.borrow_mut().clear();
                    populate_user_list(&player_list, &[]);
                    connection_status.set_text("Desconectado");
                    disconnect.set_sensitive(false);
                    username_entry.set_sensitive(true);
                    password_entry.set_sensitive(true);
                    connect_button.set_sensitive(true);
                    gtk::glib::ControlFlow::Break
                }
            }
        });
    });

    let output_for_disconnect = output.clone();
    let sender_for_disconnect = lobby_sender.clone();
    disconnect.connect_clicked(move |_| {
        if let Some(sender) = sender_for_disconnect.borrow().as_ref() {
            if sender.send(fightcade::LobbyCommand::Disconnect).is_err() {
                output_for_disconnect.set_text("A conexão do lobby já foi encerrada.");
            }
        }
    });

    let selected_for_join = selected_channel.clone();
    let joined_for_join = joined_channels.clone();
    let sender_for_join = lobby_sender.clone();
    let output_for_join = output.clone();
    let away_for_join = away.clone();
    join.connect_clicked(move |_| {
        let Some(channel) = selected_for_join.borrow().clone() else {
            output_for_join.set_text("Selecione uma sala antes de entrar.");
            return;
        };
        let Some(sender) = sender_for_join.borrow().clone() else {
            output_for_join.set_text("Conecte-se ao lobby primeiro.");
            return;
        };
        let command = if joined_for_join.borrow().contains(&channel) {
            fightcade::LobbyCommand::Leave {
                channel: channel.clone(),
            }
        } else {
            fightcade::LobbyCommand::Join {
                channel: channel.clone(),
                away: away_for_join.is_active(),
            }
        };
        if sender.send(command).is_err() {
            output_for_join.set_text("Não foi possível enviar a solicitação ao lobby.");
        }
    });

    let opponent_for_challenge = opponent.clone();
    let selected_for_challenge = selected_channel.clone();
    let joined_for_challenge = joined_channels.clone();
    let sender_for_challenge = lobby_sender.clone();
    let output_for_challenge = output.clone();
    let ranked_for_challenge = ranked.clone();
    challenge.connect_clicked(move |_| {
        let Some(channel) = selected_for_challenge.borrow().clone() else {
            output_for_challenge.set_text("Selecione uma sala.");
            return;
        };
        if !joined_for_challenge.borrow().contains(&channel) {
            output_for_challenge.set_text("Entre na sala antes de desafiar um jogador.");
            return;
        };
        let opponent_name = opponent_for_challenge.text().trim().to_owned();
        if opponent_name.is_empty() {
            output_for_challenge.set_text("Informe o nome do oponente.");
            return;
        }
        let sender = sender_for_challenge.borrow().clone();
        if let Some(sender) = sender {
            if sender
                .send(fightcade::LobbyCommand::Challenge {
                    channel,
                    opponent: opponent_name,
                    ranked: ranked_for_challenge.is_active(),
                })
                .is_err()
            {
                output_for_challenge.set_text("Não foi possível enviar o desafio.");
            }
        }
    });

    let sender_for_accept = lobby_sender.clone();
    let pending_for_accept = pending_challenge.clone();
    let output_for_accept = output.clone();
    let accept_for_callback = accept.clone();
    let challenge_status_for_accept = challenge_status.clone();
    let selected_for_accept = selected_channel.clone();
    let joined_for_accept = joined_channels.clone();
    let connected_for_accept = is_connected.clone();
    let room_controls_for_accept = room_controls.clone();
    accept.connect_clicked(move |_| {
        let pending = pending_for_accept.borrow().clone();
        let Some(incoming) = pending else {
            output_for_accept.set_text("Nenhum desafio pendente para aceitar.");
            return;
        };
        let Some(sender) = sender_for_accept.borrow().clone() else {
            output_for_accept.set_text("Conecte-se ao lobby para aceitar desafios.");
            return;
        };
        if sender
            .send(fightcade::LobbyCommand::Accept {
                channel: incoming.channel,
                opponent: incoming.opponent,
                challenge_id: incoming.challenge_id,
                ranked: incoming.ranked,
            })
            .is_err()
        {
            output_for_accept.set_text("Não foi possível aceitar o desafio.");
            return;
        }
        *pending_for_accept.borrow_mut() = None;
        accept_for_callback.set_sensitive(false);
        challenge_status_for_accept.set_text("Desafio aceito.");
        update_room_controls(
            selected_for_accept.borrow().as_deref(),
            connected_for_accept.get(),
            &joined_for_accept.borrow(),
            &room_controls_for_accept,
        );
    });

    let sender_for_away = lobby_sender.clone();
    let selected_for_away = selected_channel.clone();
    let joined_for_away = joined_channels.clone();
    let output_for_away = output.clone();
    away.connect_toggled(move |check| {
        let Some(channel) = selected_for_away.borrow().clone() else {
            return;
        };
        if !joined_for_away.borrow().contains(&channel) {
            return;
        }
        if let Some(sender) = sender_for_away.borrow().clone() {
            if sender
                .send(fightcade::LobbyCommand::SetAway {
                    channel,
                    away: check.is_active(),
                })
                .is_err()
            {
                output_for_away.set_text("Não foi possível atualizar o status de presença.");
            }
        }
    });

    let sender_for_chat = lobby_sender.clone();
    let selected_for_chat = selected_channel.clone();
    let joined_for_chat = joined_channels.clone();
    let output_for_chat = output.clone();
    let entry_for_send = chat_entry.clone();
    send_chat.connect_clicked(move |_| {
        send_chat_message(
            &entry_for_send,
            &selected_for_chat,
            &joined_for_chat,
            &sender_for_chat,
            &output_for_chat,
        );
    });
    let sender_for_activate = lobby_sender.clone();
    let selected_for_activate = selected_channel.clone();
    let joined_for_activate = joined_channels.clone();
    let output_for_activate = output.clone();
    chat_entry.connect_activate(move |entry| {
        send_chat_message(
            entry,
            &selected_for_activate,
            &joined_for_activate,
            &sender_for_activate,
            &output_for_activate,
        );
    });

    page
}

fn populate_channel_list(
    list: &ListBox,
    channels: &[fightcade::Channel],
    query: &str,
) -> Vec<fightcade::Channel> {
    clear_list_box(list);
    let query = query.trim().to_lowercase();
    let filtered = channels
        .iter()
        .filter(|channel| {
            query.is_empty()
                || channel.name.to_lowercase().contains(&query)
                || channel.title.to_lowercase().contains(&query)
                || channel
                    .game_id
                    .as_ref()
                    .is_some_and(|game| game.to_lowercase().contains(&query))
        })
        .cloned()
        .collect::<Vec<_>>();

    for channel in &filtered {
        let row = ListBoxRow::new();
        let content = GtkBox::new(Orientation::Horizontal, 8);
        let title = Label::new(Some(&channel.title));
        title.set_halign(gtk::Align::Start);
        title.set_hexpand(true);
        let players = Label::new(Some(
            &channel
                .players
                .map(|count| count.to_string())
                .unwrap_or_else(|| "—".to_owned()),
        ));
        players.add_css_class("dim-label");
        content.append(&title);
        content.append(&players);
        row.set_child(Some(&content));
        list.append(&row);
    }
    filtered
}

fn populate_user_list(list: &ListBox, users: &[String]) -> Vec<String> {
    clear_list_box(list);
    let mut users = users.to_vec();
    users.sort_by_key(|username| username.to_lowercase());
    users.dedup_by(|left, right| left.eq_ignore_ascii_case(right));
    for username in &users {
        let row = ListBoxRow::new();
        let label = Label::new(Some(username));
        label.set_halign(gtk::Align::Start);
        label.set_margin_top(4);
        label.set_margin_bottom(4);
        label.set_margin_start(6);
        label.set_margin_end(6);
        row.set_child(Some(&label));
        list.append(&row);
    }
    users
}

fn clear_list_box(list: &ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

fn format_channel_details(channel: &fightcade::Channel) -> String {
    let game = channel
        .game_id
        .as_deref()
        .map(|game| format!(" · {game}"))
        .unwrap_or_default();
    let emulator = channel
        .emulator
        .as_deref()
        .map(|emulator| format!(" · {emulator}"))
        .unwrap_or_default();
    let players = channel
        .players
        .map(|count| format!(" · {count} jogadores"))
        .unwrap_or_default();
    format!("{}{}{}{}", channel.name, game, emulator, players)
}

#[derive(Clone)]
struct RoomControlWidgets {
    join: Button,
    chat_entry: Entry,
    send_chat: Button,
    challenge: Button,
    away: CheckButton,
    opponent: Entry,
}

fn update_room_controls(
    selected: Option<&str>,
    connected: bool,
    joined: &HashSet<String>,
    widgets: &RoomControlWidgets,
) {
    let is_joined = selected.is_some_and(|channel| joined.contains(channel));
    widgets.join.set_label(if is_joined {
        "Sair da sala"
    } else {
        "Entrar na sala"
    });
    widgets.join.set_sensitive(connected && selected.is_some());
    widgets.chat_entry.set_sensitive(connected && is_joined);
    widgets.send_chat.set_sensitive(connected && is_joined);
    widgets
        .challenge
        .set_sensitive(connected && is_joined && !widgets.opponent.text().trim().is_empty());
    widgets.away.set_sensitive(connected && is_joined);
}

fn append_chat_message(buffer: &TextBuffer, message: &str) {
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, &format!("{message}\n"));
}

fn send_chat_message(
    entry: &Entry,
    selected: &Rc<RefCell<Option<String>>>,
    joined: &Rc<RefCell<HashSet<String>>>,
    sender: &Rc<RefCell<Option<tokio::sync::mpsc::UnboundedSender<fightcade::LobbyCommand>>>>,
    status: &Label,
) {
    let text = entry.text().trim().to_owned();
    if text.is_empty() {
        return;
    }
    let Some(channel) = selected.borrow().clone() else {
        status.set_text("Selecione uma sala para conversar.");
        return;
    };
    if !joined.borrow().contains(&channel) {
        status.set_text("Entre na sala antes de enviar mensagens.");
        return;
    }
    let Some(sender) = sender.borrow().clone() else {
        status.set_text("Conecte-se ao lobby para conversar.");
        return;
    };
    if sender
        .send(fightcade::LobbyCommand::Chat { channel, text })
        .is_err()
    {
        status.set_text("Não foi possível enviar a mensagem ao lobby.");
        return;
    }
    entry.set_text("");
}

fn build_page(
    title: &str,
    description: &str,
    button_label: &str,
    placeholder: Option<&str>,
) -> (GtkBox, Label, Button, Option<Entry>) {
    let page = GtkBox::new(Orientation::Vertical, 12);
    page.set_margin_top(32);
    page.set_margin_bottom(24);
    page.set_margin_start(32);
    page.set_margin_end(32);

    let heading = Label::new(Some(title));
    heading.add_css_class("title-1");
    heading.set_halign(gtk::Align::Start);

    let description = Label::new(Some(description));
    description.set_wrap(true);
    description.set_halign(gtk::Align::Start);

    let controls = GtkBox::new(Orientation::Horizontal, 8);
    let entry = placeholder.map(|placeholder| {
        let entry = Entry::new();
        entry.set_placeholder_text(Some(placeholder));
        entry.set_hexpand(true);
        controls.append(&entry);
        entry
    });
    let button = Button::with_label(button_label);
    controls.append(&button);

    let output = Label::new(Some("Os resultados aparecerão aqui."));
    output.set_wrap(true);
    output.set_selectable(true);
    output.set_halign(gtk::Align::Start);
    output.set_valign(gtk::Align::Start);

    let scrolled = ScrolledWindow::builder()
        .vexpand(true)
        .child(&output)
        .build();

    page.append(&heading);
    page.append(&description);
    page.append(&controls);
    page.append(&scrolled);
    (page, output, button, entry)
}

fn start_request(
    output: Label,
    button: Button,
    request: impl FnOnce() -> Result<String, String> + Send + 'static,
) {
    output.set_text("Conectando ao serviço Fightcade...");
    button.set_sensitive(false);

    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(request());
    });

    gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
        match receiver.try_recv() {
            Ok(Ok(response)) => output.set_text(&response),
            Ok(Err(error)) => output.set_text(&format!("Falha na consulta: {error}")),
            Err(TryRecvError::Empty) => return gtk::glib::ControlFlow::Continue,
            Err(TryRecvError::Disconnected) => {
                output.set_text("A consulta terminou sem retornar um resultado.");
            }
        }
        button.set_sensitive(true);
        gtk::glib::ControlFlow::Break
    });
}

#[cfg(test)]
mod tests {
    use super::{parse_rom_directories, serialize_rom_directories};
    use std::path::PathBuf;

    #[test]
    fn rom_path_settings_round_trip_multiple_directories() {
        let paths = vec![
            PathBuf::from("/home/player/ROMs/arcade"),
            PathBuf::from("/mnt/games/ROM sets"),
        ];
        let serialized = serialize_rom_directories(&paths);

        assert_eq!(parse_rom_directories(&serialized), paths);
        assert_eq!(
            parse_rom_directories("\n/home/player/ROMs/arcade\n\n/mnt/games/ROM sets\n"),
            paths
        );
    }
}
