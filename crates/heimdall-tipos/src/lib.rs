//! Tipos trocados entre o núcleo, a camada Kotlin (como JSON) e a interface.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Etapa {
    pub nome: String,
    pub ok: bool,
    pub detalhe: String,
}

/// Resultado de um teste. `pulado` indica que faltou um pré-requisito.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Passo {
    pub nome: String,
    pub ok: bool,
    pub pulado: bool,
    pub resumo: String,
    pub etapas: Vec<Etapa>,
}

impl Passo {
    pub fn novo(nome: &str) -> Self {
        Self {
            nome: nome.into(),
            ..Self::default()
        }
    }

    pub fn etapa(&mut self, nome: &str, ok: bool, detalhe: impl Into<String>) {
        self.etapas.push(Etapa {
            nome: nome.into(),
            ok,
            detalhe: detalhe.into(),
        });
    }

    pub fn concluir(mut self, resumo: impl Into<String>) -> Self {
        self.ok = self.etapas.iter().all(|e| e.ok);
        self.resumo = resumo.into();
        self
    }

    pub fn falhar(mut self, erro: impl Into<String>) -> Self {
        self.ok = false;
        self.resumo = erro.into();
        self
    }
}

/// Uma execução, gravada em disco para a tela mostrar depois.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Registro {
    /// Milissegundos desde 1970.
    pub quando: u64,
    /// `app`, `tile` ou `widget`.
    pub origem: String,
    /// Havia uma Activity viva neste processo no início?
    pub app_aberto: bool,
    pub processo: i32,
    pub duracao_ms: u64,
    pub passos: Vec<Passo>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Par {
    pub endereco: String,
    pub codigo: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EstadoShizuku {
    pub instalado: bool,
    pub ativo: bool,
    pub permitido: bool,
    /// 2000 é o shell; 0 é root.
    pub uid: Option<i32>,
    pub versao: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Estado {
    pub aparelho: String,
    pub sdk: i32,
    /// Pasta privada do app, informada pelo Kotlin.
    pub dir: String,
    pub notificacoes: bool,
    pub rede_local: bool,
    pub executando: bool,
    pub shizuku: EstadoShizuku,
    pub registros: Vec<Registro>,
    pub par: Option<Par>,
}

/// O que a interface pode pedir à camada Kotlin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Acao {
    PedirPermissoes,
    PedirShizuku,
    IniciarSaves,
    IniciarTrabalho,
    IniciarRede,
    AdicionarTile,
    AdicionarWidget,
}

impl Acao {
    /// Nome do comando no plugin Kotlin.
    pub fn comando(self) -> &'static str {
        match self {
            Self::PedirPermissoes => "pedirPermissoes",
            Self::PedirShizuku => "pedirShizuku",
            Self::IniciarSaves => "iniciarSaves",
            Self::IniciarTrabalho => "iniciarTrabalho",
            Self::IniciarRede => "iniciarRede",
            Self::AdicionarTile => "adicionarTile",
            Self::AdicionarWidget => "adicionarWidget",
        }
    }
}

/// Variáveis CSS (nome sem `--`, valor `#rrggbb`) para cada tema.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cores {
    pub claro: BTreeMap<String, String>,
    pub escuro: BTreeMap<String, String>,
}
