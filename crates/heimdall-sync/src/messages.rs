//! What the person reads when something goes wrong here.

pub const NOT_PAIRED: &str =
    "Este celular ainda não tem um par. Pareie com o outro celular e tente de novo.";
pub const CANCELLED: &str = "Cancelado. Nada foi alterado.";
pub const STALE_PLAN: &str = "Esta comparação não vale mais. Compare os celulares de novo.";
pub const BUSY: &str = "Outra sincronização entre os dois celulares ainda não terminou. Espere ela \
     acabar e tente de novo.";
pub const OUTDATED: &str = "Os dois celulares estão com versões diferentes do Heimdall. Atualize o \
     app nos dois e tente de novo.";
pub const OUTDATED_FOR_GAME: &str = "O Heimdall do outro celular não conhece este jogo. \
     Atualize o app nele.";
pub const GARBLED: &str = "O outro celular respondeu algo que o Heimdall não entendeu. Atualize o \
     app nos dois celulares e tente de novo.";
pub const DISCONNECTED: &str = "A conexão com o outro celular caiu. Deixe o Heimdall aberto nos \
     dois, um perto do outro, e sincronize de novo.";
pub const UNCONFIRMED: &str = "A conexão caiu antes de confirmar se este save chegou. Sincronize de \
     novo: o Heimdall confere o que já foi copiado.";

pub const NO_NETWORK: &str = "Este celular não está em uma rede que o outro alcance. Conecte os \
     dois ao mesmo Wi-Fi, ou ligue o ponto de acesso em um e conecte o outro nele, e tente de novo.";
pub const NO_LISTENER: &str = "O Heimdall não conseguiu receber conexões neste celular. Feche o \
     app, abra de novo e tente outra vez.";
pub const NO_INVITATION: &str = "Não há convite aberto. Mostre um novo código.";
pub const INVITATION_REPLACED: &str = "Este convite foi encerrado. Mostre um novo código.";
pub const INVITATION_EXPIRED: &str = "O código venceu. Mostre um novo código e leia-o com o outro \
     celular.";
pub const INVITATION_REFUSED: &str = "Este código venceu ou já foi usado. Mostre um novo código no \
     outro celular e leia de novo.";
pub const NOT_AN_INVITATION: &str = "Este código não é um convite do Heimdall. Abra o Heimdall no \
     outro celular, toque em parear e leia o código que aparece lá.";
pub const OWN_INVITATION: &str =
    "Este código é deste mesmo celular. Leia o código que aparece no outro.";
pub const NOT_RECOGNIZED: &str = "O outro celular não reconheceu este como par. Se o pareamento foi \
     desfeito nele, pareie os dois de novo. Se não foi, tente outra vez.";

pub const NOT_SAVED: &str = "O Heimdall não conseguiu gravar os próprios dados. Libere espaço no \
     celular e tente de novo.";
pub const FREE_ROOM: &str = "Libere espaço no celular e tente de novo.";
pub const NOT_READ: &str = "O Heimdall não conseguiu ler os próprios dados. Nas configurações do \
     Android, limpe os dados do app e pareie de novo. Seus saves não são apagados, mas os backups \
     guardados no Heimdall podem ser.";
pub const NO_RANDOM: &str = "O Android não forneceu o necessário para uma conexão segura. Reinicie \
     o celular e tente de novo.";

pub const CHANGED: &str = "O save mudou depois da comparação. Feche o jogo nos dois celulares e \
     compare de novo.";
pub const NO_SOURCE: &str = "O celular de origem não tem esse save, ou não deu para lê-lo inteiro. \
     Escolha o outro sentido ou compare de novo.";
pub const TOO_BIG: &str = "Este save é maior do que o Heimdall consegue copiar com segurança. Ele \
     ficou como estava.";
pub const NO_ROOM_HERE: &str = "Já há versões demais esperando a sua resposta. Use ou descarte \
     alguma e tente de novo.";
pub const NOT_THE_ONE: &str = "Esta versão não é a que o nome dela diz. Nada foi alterado.";
pub const NO_ROOM: &str = "O outro celular já guarda versões demais à espera de resposta.";
pub const NOT_NOW: &str = "Não dá para usar esta versão agora. Nada foi alterado.";
pub const NO_LONGER_HERE: &str = "Esta versão não está mais guardada aqui. Compare os celulares.";
pub const NO_SPACE: &str = "Falta espaço para receber o save. Libere espaço e sincronize de novo.";
pub const NOT_RECEIVED: &str = "Não deu para guardar o save recebido. Nada foi alterado. Feche o \
     Heimdall, abra de novo e sincronize.";
pub const NOT_WHOLE: &str = "O save não chegou inteiro, nem enviado por completo. Nada foi alterado: \
     o save que já estava no celular continua como era. Sincronize de novo.";
pub const NOT_SENT: &str = "Não deu para ler a cópia do save na hora de enviar. Nada foi alterado. \
     Sincronize de novo.";
pub const DIFFERENT: &str = "O save foi copiado, mas não ficou igual ao do outro celular. Pode haver \
     arquivos antigos de um save apagado com o mesmo nome. Se havia uma versão antes, ela está nos \
     backups. Compare de novo.";
pub const UNCHECKED: &str = "O save foi copiado, mas não deu para conferir se ficou igual. Compare \
     de novo antes de jogar.";
pub const INSTALL_TOO_SLOW: &str = "A gravação do save está demorando mais que o normal e pode \
     ainda estar em andamento. Espere um minuto e compare de novo antes de jogar.";
pub const TOO_SLOW: &str =
    "A leitura dos saves demorou demais. Espere um minuto e compare de novo.";

pub fn not_found(name: &str) -> String {
    format!(
        "Não achei o outro celular ({name}). Abra o Heimdall nele e confira se os dois estão no \
         mesmo Wi-Fi. Se já estiverem, o roteador pode estar impedindo que um veja o outro: ligue o \
         ponto de acesso de um celular, conecte o outro nele e tente de novo."
    )
}

pub const INVITER_NOT_FOUND: &str = "Não achei o celular que mostrou o código. Deixe o código \
     aberto nele e confira se os dois estão no mesmo Wi-Fi. Se já estiverem, o roteador pode estar \
     impedindo que um veja o outro: ligue o ponto de acesso de um celular, conecte o outro nele, \
     mostre um novo código e leia de novo.";

pub fn here(message: &str) -> String {
    format!("Neste celular: {message}")
}

pub fn there(name: &str, message: &str) -> String {
    format!("No outro celular ({name}): {message}")
}
